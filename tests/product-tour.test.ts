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

test("an Antigravity sign-in started in the tour remains available in Settings and Connect Your AI", async t => {
  const { dom, click, button } = await mount(t, "&ai=none");
  await click("Start Tour");
  await click("Next");
  await click("Next");
  const row = () => dom.container.querySelector('[data-harness-id="antigravity"]')!;
  const field = () => row().querySelector<HTMLInputElement>("input");
  const signIn = button("Sign In", row());
  assert.ok(signIn);
  await dom.act(() => signIn.click());
  await dom.waitFor(() => Boolean(field()));

  const { AiProvidersPane } = await import("../web-local/src/components/panes/AiProvidersPane.js");
  await dom.render(createElement(AiProvidersPane, { fixtureMode: true }));
  assert.match(field()!.labels![0]!.textContent!, /Code or full URL from the Antigravity sign-in page/);
  const { ConnectAi } = await import("../web-local/src/components/onboarding/ConnectAi.js");
  await dom.render(createElement(ConnectAi, { fixtureMode: true, onConnected: () => {} }));
  assert.ok(field(), "Connect Your AI opens the row waiting for the code");
  assert.ok(button("Cancel", row()));
});

test("the tour runs over the file manager, reveals each target, and replays from About", async t => {
  const { dom, click, title, button, requests } = await mount(t, "&appUpdates=codex");
  const cardFocused = () => document.activeElement?.matches(".fm-tour-card");
  assert.equal(cardFocused(), true);
  assert.ok(document.querySelector(".fm-title-text")?.textContent);
  await click("Start Tour");
  await click("Next");
  for (const [expected, target] of [
    ["Connected Folders", "#fm-connected-folders-heading"],
    ["AI Agent Apps", ".fm-comp .composer-model-chip"],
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
    if (expected === "AI Agent Apps") {
      // Every app has one line in one group, ready apps first; Pi waits under Other AI Agent Apps until installed.
      const list = document.querySelector(".fm-tour-app-list")!;
      const rows = [...list.querySelectorAll<HTMLElement>(":scope > [data-harness-id]")].map(row => row.dataset.harnessId);
      assert.deepEqual(rows, ["claudeAgent", "codex", "antigravity", "copilot"]);
      assert.equal(document.querySelector("#fm-tour-model-label")?.textContent, "Worker Model");
      assert.match(document.querySelector("#fm-tour-body")!.textContent!, /Worker Model is the model every Worker uses/);
      // The name, a short account, the status (Ready in green), then the button; the full account and version on hover.
      const claude = list.querySelector<HTMLElement>('[data-harness-id="claudeAgent"]')!;
      assert.equal(claude.dataset.layout, "compact");
      assert.equal(claude.querySelector(".provider-row-name small")!.textContent, "Claude account");
      assert.equal(claude.querySelector<HTMLElement>(".provider-row-name small")!.title, "Uses a Claude account.");
      assert.ok(claude.querySelector(".provider-row-status.is-ready"));
      assert.equal(claude.querySelector(".provider-row-action")!.textContent, "");
      const codex = list.querySelector('[data-harness-id="codex"]')!;
      assert.equal(codex.querySelector(".provider-row-status")!.textContent, "Ready");
      await dom.act(() => button("Update", codex)!.click());
      assert.ok(button("Updating Codex…", document.querySelector(".fm-sidebar-foot")!));
      await dom.act(() => button("Cancel", codex)!.click());
      assert.ok(button("Update", codex));
      const copilot = list.querySelector('[data-harness-id="copilot"]')!;
      assert.equal(copilot.querySelector(".provider-row-status")!.textContent, "Not Installed");
      assert.ok(button("Install", copilot));
      const others = list.querySelector(".fm-tour-other-apps")!;
      const toggle = others.querySelector<HTMLButtonElement>("button[aria-expanded]")!;
      assert.equal(toggle.getAttribute("aria-expanded"), "false");
      await dom.act(() => toggle.click());
      assert.deepEqual([...others.querySelectorAll<HTMLElement>("[data-harness-id]")].map(row => row.dataset.harnessId), ["pi"]);
      await dom.act(() => toggle.click());
      assert.equal(button("Check Again", document.querySelector(".fm-tour-card")!), undefined, "with an app ready, a focus check is enough");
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

test("an empty profile makes a plain folder, opens it and connects it through Info", async t => {
  const { dom, click, title, button, requests } = await mount(t, "&folders=none");
  // Give the real controls distinct positions in the layout-free DOM.
  const positions = new Map([
    ["Documents", 16], ["AmpleFile", 276], ["Connect This Folder", 810], ["sidebar row", 20],
  ]);
  t.mock.method(HTMLElement.prototype, "getBoundingClientRect", function (this: HTMLElement) {
    const label = this.matches(".fm-sidebar-node .fm-sidebar-item") ? "sidebar row" : this.dataset.fmPath ?? this.textContent;
    return new window.DOMRect(positions.get(label ?? "") ?? 0, 80, 100, 24);
  });
  const spotlightAt = (left: number) => dom.waitFor(() =>
    document.querySelector<HTMLElement>(".fm-tour")?.style.getPropertyValue("--spot-x") === `${left - 3}px`);
  await click("Start Tour");
  await click("Next");
  assert.equal(title(), "Try a Folder");
  await spotlightAt(16);
  const connectedRows = () => document.querySelectorAll('[aria-labelledby="fm-connected-folders-heading"] .fm-sidebar-item');
  assert.equal(document.querySelector(".fm-title-text")?.textContent, "Documents");
  assert.equal(connectedRows().length, 0);
  await click("Make the Folder");
  const tile = () => document.querySelector<HTMLElement>('[data-fm-path="AmpleFile"]');
  assert.equal(tile()?.getAttribute("aria-selected"), "true");
  assert.equal(title(), "AmpleFile");
  await spotlightAt(276);
  assert.equal(button("Next", document.querySelector(".fm-tour-card")!), undefined);
  await dom.act(() => tile()!.click());
  assert.equal(connectedRows().length, 0);
  assert.equal(document.querySelector(".fm-title-text")?.textContent, "Documents");
  // A menu or another navigation can change the view while the tour waits.
  await dom.act(() => button("Desktop", document.querySelector(".fm-sidebar")!)!.click());
  await dom.waitFor(() => tile()?.getAttribute("aria-selected") === "true");
  await dom.act(() => { tile()!.dispatchEvent(new window.MouseEvent("dblclick", { bubbles: true })); });
  assert.equal(title(), "Connect This Folder");
  await spotlightAt(810);
  assert.equal(document.querySelector(".fm-title-text")?.textContent, "AmpleFile");
  assert.equal(connectedRows().length, 0);
  await dom.act(() => button("Desktop", document.querySelector(".fm-sidebar")!)!.click());
  assert.equal(document.querySelector(".fm-title-text")?.textContent, "AmpleFile");
  const connect = button("Connect This Folder", document.querySelector('[aria-label="Info"]')!)!;
  await dom.act(() => connect.click());
  await dom.waitFor(() => title() === "Connected Folder");
  await spotlightAt(20);
  assert.equal(connectedRows().length, 1);
  assert.equal(connectedRows()[0]?.textContent, "AmpleFile");
  assert.equal(connectedRows()[0]?.getAttribute("aria-current"), "page");
  assert.ok(connectedRows()[0]?.closest(".is-arriving"));
  assert.equal(document.querySelector("#fm-tour-body")?.textContent, "Chats are saved in this folder’s hidden .amplefile folder and move with it. AmpleFile keeps model choices and History separately on this Mac.");
  await click("Next");
  assert.equal(title(), "AI Agent Apps");
  assert.deepEqual(requests, []);
});

test("an empty profile can continue without a ready app", async t => {
  const { dom, click, title, button } = await mount(t, "&folders=none&ai=none");
  window.localStorage.setItem("amplefile.file-manager.welcome-done.v1", "true");
  assert.equal(firstTourStep(false), "opening");
  window.localStorage.setItem(tourDoneKey, "true");
  assert.equal(firstTourStep(false), null);
  assert.equal(firstTourStep(true), "opening", "explicit preview can replay");
  await click("Start Tour");
  await click("Next");
  await click("Choose Another Folder…");
  await click("Pictures");
  await dom.act(() => button("Connect This Folder", document.querySelector(".fm-panel")!)!.click());
  await click("Next");
  assert.equal(title(), "AI Agent Apps");
  assert.ok(document.querySelector(".fm-comp .composer-set-up-ai"));
  const list = document.querySelector(".fm-tour-app-list")!;
  assert.equal(list.querySelectorAll("[data-harness-id]").length, 5);
  const copilot = list.querySelector('[data-harness-id="copilot"]')!;
  assert.equal(copilot.closest(".fm-tour-other-apps"), null);
  assert.equal(copilot.textContent, "GitHub CopilotGitHub accountNot InstalledInstall");
  await dom.act(() => button("Install", copilot)!.click());
  assert.match(copilot.textContent!, /Installing…/);
  await dom.act(() => button("Cancel", copilot)!.click());
  assert.ok(button("Install", copilot));
  assert.equal(document.querySelector(".fm-tour-model"), null);
  assert.ok(button("Check Again", document.querySelector(".fm-tour-card")!));
  const codex = list.querySelector('[data-harness-id="codex"]')!;
  assert.ok(button("Install", codex));
  const pi = list.querySelector('[data-harness-id="pi"]')!;
  const others = pi.closest(".fm-tour-other-apps")!;
  const toggle = others.querySelector<HTMLButtonElement>("button[aria-expanded]")!;
  assert.equal(toggle.getAttribute("aria-expanded"), "false");
  await dom.act(() => toggle.click());
  await dom.act(() => button("Install", pi)!.click());
  assert.match(pi.textContent!, /Installing…/);
  await dom.act(() => button("Cancel", pi)!.click());
  assert.ok(button("Install", pi));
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
  await click("Next");
  await click("Choose Another Folder…");
  await click("New Folder…");
  const dialog = document.querySelector('[role="dialog"]')!;
  const field = dialog.querySelector("input")!;
  await dom.act(() => {
    Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value")!.set!.call(field, "Clippings");
    field.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  await dom.act(() => button("Create Folder", dialog)!.click());
  await dom.waitFor(() => title() === "Connected Folder");
  assert.equal(document.querySelector(".fm-title-text")?.textContent, "Clippings");
  assert.deepEqual(requests, []);
});

test("when Documents cannot be opened, choose another Standard Folder and connect it through Info", async t => {
  const { dom, click, title, button, requests } = await mount(t, "&folders=none&documents=denied");
  await click("Start Tour");
  await click("Next");
  assert.equal(document.querySelector("#fm-tour-body")?.textContent, "AmpleFile couldn’t open Documents.");
  assert.equal(button("Make the Folder"), undefined);
  await click("Choose Another Folder…");
  assert.ok(button("Choose a Folder…") && button("New Folder…"));
  await click("Downloads");
  assert.equal(title(), "Connect This Folder");
  assert.equal(document.querySelector(".fm-title-text")?.textContent, "Downloads");
  await dom.act(() => button("Connect This Folder", document.querySelector(".fm-panel")!)!.click());
  await dom.waitFor(() => title() === "Connected Folder");
  assert.equal(document.querySelector('[aria-labelledby="fm-connected-folders-heading"] [aria-current="page"]')?.textContent, "Downloads");
  assert.deepEqual(requests, []);
});

test("replaying after Skip selects the same sample folder and the picker still waits for Info", async t => {
  const { dom, click, button, title, requests } = await mount(t, "&folders=none");
  await click("Start Tour");
  await click("Next");
  await click("Make the Folder");
  await click("Skip");
  await dom.act(() => button("Settings")!.click());
  await dom.act(() => document.querySelector<HTMLButtonElement>("#settings-tab-about")!.click());
  await click("Take the Tour");
  await click("Start Tour");
  await click("Next");
  await click("Make the Folder");
  assert.deepEqual([...document.querySelectorAll('[data-fm-path^="AmpleFile"]')].map(el => el.getAttribute("data-fm-path")), ["AmpleFile"]);
  assert.equal(document.querySelector('[data-fm-path="AmpleFile"]')?.getAttribute("aria-selected"), "true");
  await click("Skip");
  await dom.act(() => button("Settings")!.click());
  await dom.act(() => document.querySelector<HTMLButtonElement>("#settings-tab-about")!.click());
  await click("Take the Tour");
  await click("Start Tour");
  await click("Next");
  await click("Choose Another Folder…");
  await click("Choose a Folder…");
  assert.equal(title(), "Connect This Folder");
  assert.equal(document.querySelector(".fm-title-text")?.textContent, "Home projects");
  assert.equal(document.querySelectorAll('[aria-labelledby="fm-connected-folders-heading"] .fm-sidebar-item').length, 0);
  assert.deepEqual(requests, []);
});

test("Tab reaches the selected folder's grid and the ordinary open command reaches Info", async t => {
  const { dom, click, title } = await mount(t, "&folders=none");
  await click("Start Tour");
  await click("Next");
  await click("Make the Folder");
  await dom.press("Tab", { shiftKey: true });
  assert.equal(document.activeElement?.getAttribute("aria-label"), "Documents contents");
  await dom.press("ArrowDown", { metaKey: true });
  assert.equal(title(), "Connect This Folder");
  await dom.press("Tab", { shiftKey: true });
  assert.equal(document.activeElement?.textContent, "Connect This Folder");
  await dom.press("Escape");
  assert.equal(title(), undefined);
  assert.equal(document.querySelectorAll('[aria-labelledby="fm-connected-folders-heading"] .fm-sidebar-item').length, 0);
});

test("a tour suggestion starts a Chat in the folder shown", async t => {
  const { dom, click, title } = await mount(t);
  await click("Start Tour");
  await click("Next");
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
  await click("Next");
  assert.equal(getComputedStyle(document.querySelector(".fm-tour-ring")!).transition, "none", "the spotlight never exposes the space between targets");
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
