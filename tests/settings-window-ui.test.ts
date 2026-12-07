import assert from "node:assert/strict";
import { createRequire, registerHooks } from "node:module";
import test from "node:test";
import { createElement, useState } from "react";
import type { ConnectedFolderSummary } from "../web-local/src/types.js";
import { createDomHarness } from "./support/dom.js";

// The real modal includes brand artwork. Node needs only the asset URL; the
// browser visual pass checks the actual images and CSS.
const iconNames = Object.keys(createRequire(import.meta.url)("@fluentui/react-icons")).filter((name) => /^[A-Za-z_$][\w$]*$/.test(name));
const assets = registerHooks({
  resolve(specifier, context, next) { return specifier === "@fluentui/react-icons" ? { url: "test:settings-icons", shortCircuit: true } : next(specifier, context); },
  load(url, context, next) {
  if (url === "test:settings-icons") return { format: "module", source: iconNames.map((name) => `export const ${name}=${name === "bundleIcon" ? "(filled)=>filled" : "()=>null"};`).join("\n"), shortCircuit: true };
  if (/\.(png|svg)$/.test(url)) return { format: "module", source: `export default ${JSON.stringify(url)};`, shortCircuit: true };
  return next(url, context);
} });
const { DesktopSettingsModal: SettingsModal } = await import("../web-local/src/components/modals/DesktopSettingsModal.js");
assets.deregister();
const { useApplicationAppearance } = await import("../web-local/src/hooks/useApplicationAppearance.js");
function DesktopSettingsModal(props: Omit<Parameters<typeof SettingsModal>[0], "appearance">) {
  const appearance = useApplicationAppearance({ fixtureMode: true });
  return createElement(SettingsModal, { ...props, appearance });
}

const connectedFolder = { id: "settings-test", name: "Workshop", connectedFolderRoot: "/synthetic/workshop" } as ConnectedFolderSummary;

test("Settings navigation keeps AI Providers as it was left, isolates tab groups and restores focus on close", async (t) => {
  const dom = await createDomHarness();
  t.after(() => dom.cleanup());
  HTMLElement.prototype.scrollIntoView = () => {};
  window.matchMedia = (() => ({ matches: false, addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;
  function Screen() {
    const [open, setOpen] = useState(false);
    return createElement("div", null,
      createElement("button", { id: "settings-opener", onClick: () => setOpen(true) }, "Settings"),
      open ? createElement(DesktopSettingsModal, {
        connectedFolder, fixtureMode: true, updateStatus: null, onClose: () => setOpen(false),
      }) : null);
  }
  await dom.render(createElement(Screen));
  const opener = document.getElementById("settings-opener")!;
  opener.focus();
  await dom.act(() => opener.click());
  const click = async (id: string) => dom.act(() => document.getElementById(id)!.click());
  const nav = document.querySelector('[aria-label="Settings sections"]')!;
  assert.equal(nav.querySelectorAll('[tabindex="0"]').length, 1);
  document.getElementById("settings-tab-appearance")!.focus();
  await dom.press("ArrowDown");
  assert.equal(document.activeElement?.id, "settings-tab-ai-providers");
  // A key being typed is half-done work: leaving the page and coming back finds it open.
  const addKey = () => [...document.querySelectorAll<HTMLButtonElement>('.ai-models-provider-item[data-provider-id="openai"] button')].find((button) => button.textContent === "Add Key");
  await dom.waitFor(() => Boolean(addKey()));
  assert.match(document.getElementById("settings-panel-ai-providers")!.textContent!, /AI Agent Apps.*Claude Code.*Ready.*Image Providers/s);
  assert.doesNotMatch(document.getElementById("settings-panel-ai-providers")!.textContent!, /This Worker|Worker Instructions|Make Default/, "which model runs what is the AI Models page");
  await dom.act(() => addKey()!.click());
  assert.ok(document.getElementById("ai-models-api-key"));
  await click("settings-tab-appearance");
  assert.equal(document.getElementById("settings-panel-ai-providers")?.hidden, true);
  await click("settings-tab-ai-providers");
  assert.ok(document.getElementById("ai-models-api-key"));
  assert.equal(document.getElementById("settings-panel-ai-providers")?.hidden, false);

  // AI Models is one table: the default, the AmpleFile Agent, and each Connected Folder.
  await click("settings-tab-ai-models");
  await dom.waitFor(() => Boolean(document.querySelector('[data-model-defaults-row="agent"]')));
  assert.deepEqual([...document.querySelectorAll<HTMLElement>("[data-model-defaults-row]")].map((row) => row.dataset.modelDefaultsRow), ["default", "agent"]);
  await click("settings-tab-ai-providers");
  assert.equal(document.activeElement?.id, "settings-tab-ai-providers");
  assert.equal(document.getElementById("settings-tab-ai-providers")?.getAttribute("aria-selected"), "true");

  const content = document.querySelector<HTMLElement>(".settings-content")!;
  content.scrollTop = 250;
  await click("settings-tab-shortcuts");
  assert.equal(content.scrollTop, 0, "a newly selected settings page starts at its heading");
  assert.equal(document.getElementById("settings-tab-shortcuts")?.getAttribute("aria-selected"), "true");
  assert.equal(document.getElementById("settings-panel-shortcuts")?.getAttribute("aria-labelledby"), "settings-tab-shortcuts");

  await dom.press("Escape");
  await dom.settle();
  assert.equal(document.querySelector('[role="dialog"]'), null);
  assert.equal(document.activeElement, opener);
});

test("a repeated AI Models shortcut focuses the requested row, and preview actions stay local", async (t) => {
  const dom = await createDomHarness();
  const original = globalThis.fetch;
  const hostCalls: string[] = [];
  globalThis.fetch = (async (input: RequestInfo | URL) => {
    hostCalls.push(String(input));
    return Response.json({ error: "The preview reached the host." }, { status: 500 });
  }) as typeof fetch;
  t.after(async () => { await dom.cleanup(); globalThis.fetch = original; });
  HTMLElement.prototype.scrollIntoView = () => {};
  window.matchMedia = (() => ({ matches: false, addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;
  const screen = () => createElement(DesktopSettingsModal, {
    connectedFolder, fixtureMode: true, destination: { page: "ai-models", modelRow: "agent" }, updateStatus: null, onClose() {},
  });
  const agentRow = () => document.querySelector('[data-model-defaults-row="agent"]');
  await dom.render(screen());
  await dom.waitFor(() => Boolean(agentRow()?.contains(document.activeElement)));

  const imageModel = () => document.querySelector<HTMLButtonElement>("#image-model")!;
  await dom.act(() => imageModel().click());
  await dom.act(() => document.querySelector<HTMLButtonElement>('[role="option"][data-provider="codex"]')!.click());
  assert.equal(imageModel().dataset.provider, "codex");
  await dom.act(() => imageModel().click());
  await dom.act(() => document.querySelector<HTMLButtonElement>('[role="option"][data-model-id="automatic"]')!.click());
  assert.equal(imageModel().dataset.provider, "amplefile");

  const buttons = () => [...document.querySelectorAll<HTMLButtonElement>("button")];
  const providers = document.getElementById("settings-tab-ai-providers")!;
  providers.focus();
  await dom.act(() => providers.click());
  assert.equal(document.activeElement?.id, "settings-tab-ai-providers");
  assert.ok(!buttons().some(button => button.textContent === "Check Again"));
  assert.match(document.getElementById("settings-panel-ai-providers")!.textContent!, /Claude Code.*Ready/s);
  await dom.render(screen());
  assert.equal(document.getElementById("settings-tab-ai-models")?.getAttribute("aria-selected"), "true");
  assert.ok(agentRow()?.contains(document.activeElement));
  assert.deepEqual(hostCalls, []);
});

test("Image Providers and Image Model are usable during an Engine outage", async (t) => {
  const dom = await createDomHarness();
  const original = globalThis.fetch;
  const image = { provider: "openai", providerName: "OpenAI", id: "image", name: "Image Model" };
  let configured = false;
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const path = String(input);
    if (path.includes("/api/events")) return new Response(new ReadableStream({ start(controller) { init?.signal?.addEventListener("abort", () => controller.close(), { once: true }); } }));
    if (path.includes("/api/agent/auth")) return Response.json({ providers: [{ id: "openai", name: "OpenAI", configured }] });
    if (path.includes("/api/agent/configure")) {
      configured = true;
      return Response.json({ providers: [{ id: "openai", name: "OpenAI", configured }] });
    }
    if (path.includes("/api/agent/image-models")) return Response.json({ selected: null, selectedAvailable: true, automatic: image, models: [image] });
    if (path.includes("/api/agent/image-model")) {
      return Response.json({ selected: { provider: image.provider, id: image.id }, selectedAvailable: true, automatic: image, models: [image] });
    }
    return Response.json({ error: "The AmpleFile Engine is not running." }, { status: 503 });
  }) as typeof fetch;
  t.after(async () => { await dom.cleanup(); globalThis.fetch = original; });
  HTMLElement.prototype.scrollIntoView = () => {};
  window.matchMedia = (() => ({ matches: false, addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;
  await dom.render(createElement(DesktopSettingsModal, { connectedFolder, destination: { page: "ai-providers" }, updateStatus: null, onClose() {} }));
  const button = (text: string) => [...document.querySelectorAll("button")].find((item) => item.textContent === text);
  await dom.waitFor(() => Boolean(button("Add Key")) && /Engine is not running/.test(document.getElementById("settings-panel-ai-providers")!.textContent!));
  await dom.act(() => button("Add Key")!.click());
  await dom.act(() => {
    const input = document.getElementById("ai-models-api-key") as HTMLInputElement;
    Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value")!.set!.call(input, "test-image-key");
    input.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  await dom.act(() => button("Save Key")!.click());
  await dom.waitFor(() => Boolean(button("Change Key")));
  await dom.act(() => document.getElementById("settings-tab-ai-models")!.click());
  const imageModel = () => document.querySelector<HTMLButtonElement>("#image-model");
  await dom.waitFor(() => Boolean(imageModel()) && /Engine is not running/.test(document.getElementById("settings-panel-ai-models")!.textContent!));
  await dom.act(() => imageModel()!.click());
  await dom.act(() => document.querySelector<HTMLButtonElement>('[role="option"][data-model-id="image"]')!.click());
  await dom.waitFor(() => imageModel()?.dataset.provider === "openai");
});

test("About offers to reread an unavailable updater and shows its answer in place", async t => {
  const dom = await createDomHarness();
  t.after(dom.cleanup);
  HTMLElement.prototype.scrollIntoView = () => {};
  window.matchMedia = (() => ({ matches: false, addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;
  const { buildFixtureUpdateStatus } = await import("../web-local/src/fixtures/settings-fixture.js");
  const status = buildFixtureUpdateStatus();
  function Screen() {
    const [received, setReceived] = useState(false);
    return createElement(DesktopSettingsModal, { connectedFolder, destination: { page: "about" },
      updateStatus: received ? status : null, updateReadFailure: { message: "Updater is unavailable.", retry: () => setReceived(true) }, onClose() {} });
  }
  await dom.render(createElement(Screen));
  assert.match(dom.container.querySelector('[role="alert"]')!.textContent!, /Updater is unavailable/);
  await dom.act(() => [...dom.container.querySelectorAll("button")].find(button => button.textContent === "Try Again")!.click());
  assert.ok(dom.container.textContent!.includes(status.message));
  assert.equal(dom.container.querySelector('[role="alert"]'), null);
});

test("About shows the app's icon, name and version, one card of facts, Take the Tour, and Icon Credits folded", async t => {
  const dom = await createDomHarness();
  t.after(dom.cleanup);
  HTMLElement.prototype.scrollIntoView = () => {};
  window.matchMedia = (() => ({ matches: false, addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;
  let toured = 0;
  await dom.render(createElement(DesktopSettingsModal, { connectedFolder, fixtureMode: true, destination: { page: "about" }, updateStatus: null, onTakeTour: () => { toured += 1; }, onClose() {} }));
  const page = document.querySelector(".about-page")!;
  assert.equal(page.querySelector(".about-hero h3")!.textContent, "AmpleFile");
  const { fixtureAppVersion } = await import("../web-local/src/fixtures/settings-fixture.js");
  assert.equal(page.querySelector(".about-hero p")!.textContent, `Version ${fixtureAppVersion}`);
  assert.deepEqual([...page.querySelectorAll(".about-card > div > dt")].map((cell) => cell.textContent), ["License", "Updates"]);
  const updates = page.querySelector(".about-updates dd")!;
  assert.match(updates.textContent!, /up to date/);
  assert.ok([...updates.querySelectorAll("button")].some((button) => button.textContent === "Check for Updates"), "the update action sits in its row");
  const tour = [...page.querySelectorAll<HTMLButtonElement>(":scope > button")].find((button) => button.textContent === "Take the Tour")!;
  await dom.act(() => tour.click());
  assert.equal(toured, 1);
  const credits = page.querySelector(".icon-credits > button")!;
  assert.deepEqual([credits.textContent, credits.getAttribute("aria-expanded")], ["Icon Credits", "false"]);
});

test("Search shows only indexed folders and the bulk actions that apply", async t => {
  const dom = await createDomHarness();
  const original = globalThis.fetch;
  t.after(async () => { await dom.cleanup(); globalThis.fetch = original; });
  let failRead = true;
  let mode = "on";
  let enabled = true;
  const index = () => ({ connectedFolderId: "notes", mode, running: mode === "on", pausedFor: mode === "paused" ? "person" : undefined, files: null, state: "partial" });
  const list = () => ({ folders: [
    { id: "notes", name: "Notes", index: index() },
    { id: "receipts", name: "Receipts", index: { connectedFolderId: "receipts", mode: "off" } },
  ] });
  globalThis.fetch = (async (input, init) => {
    const path = String(input);
    if (path === "/api/settings/search") return failRead ? Response.json({ error: "Could not read preferences" }, { status: 409 }) : Response.json({ enabled });
    if (path === "/api/settings/search/folders") {
      if (init?.method === "PUT") mode = JSON.parse(String(init.body)).action === "pause" ? "paused" : "on";
      return Response.json(list());
    }
    if (path === "/api/connected-folders/notes/index") return Response.json({ index: index() });
    if (path === "/api/events") return new Response(new ReadableStream({ start(controller) { init?.signal?.addEventListener("abort", () => controller.close(), { once: true }); } }));
    throw new Error(path);
  }) as typeof fetch;
  const { SearchSettingsPane } = await import("../web-local/src/components/modals/SearchSettingsPane.js");
  const render = () => createElement(SearchSettingsPane, { fixtureMode: false, folders: [] });
  const button = (text: string) => [...dom.container.querySelectorAll("button")].find(item => item.textContent === text);
  await dom.render(render());
  await dom.waitFor(() => Boolean(button("Try Again")));
  assert.match(dom.container.textContent!, /Couldn’t read Search settings/);
  assert.doesNotMatch(dom.container.textContent!, /Reading Search Settings/);
  failRead = false;
  await dom.act(() => button("Try Again")!.click());
  await dom.waitFor(() => Boolean(button("Pause All")));
  assert.match(dom.container.textContent!, /Notes/);
  assert.doesNotMatch(dom.container.textContent!, /Receipts/);
  assert.equal(button("Resume All"), undefined);
  await dom.act(() => button("Pause All")!.click());
  await dom.waitFor(() => Boolean(button("Resume All")));
  assert.equal(button("Pause All"), undefined);
  await dom.act(() => button("Resume All")!.click());
  await dom.waitFor(() => Boolean(button("Pause All")));
  enabled = false;
  await dom.render(null);
  await dom.render(render());
  await dom.waitFor(() => dom.container.textContent!.includes("Name and text search are available."));
  assert.equal(button("Pause All"), undefined);
  assert.equal(button("Resume All"), undefined);
  assert.doesNotMatch(dom.container.textContent!, /Notes|Receipts/);
});

test("turning on a sample folder in Info makes it available to Pause All in Search", async t => {
  const dom = await createDomHarness();
  t.after(dom.cleanup);
  const { buildConnectedFolderFixture } = await import("../web-local/src/fixtures/connected-folder-fixture.js");
  const { IndexStatusTile } = await import("../web-local/src/components/file-manager/ConnectedFolderIndex.js");
  const { SearchSettingsPane } = await import("../web-local/src/components/modals/SearchSettingsPane.js");
  const fixture = buildConnectedFolderFixture();
  const folder = fixture.connectedFolders[0]!;
  const sample = fixture.recall!.index[folder.id]!;
  sample.mode = "off";
  const button = (label: string) => [...dom.container.querySelectorAll("button")].find(item => item.textContent === label);
  await dom.render(createElement(IndexStatusTile, { connectedFolderId: folder.id, fixtureMode: true, fixtureStatus: sample, onOpen() {} }));
  await dom.act(() => dom.container.querySelector<HTMLButtonElement>('[aria-label="Turn On Smart Search"]')!.click());
  await dom.render(createElement(SearchSettingsPane, { fixtureMode: true, folders: [folder], fixture }));
  await dom.waitFor(() => Boolean(button("Pause All")));
  await dom.act(() => button("Pause All")!.click());
  assert.ok(button("Resume All"));
  assert.equal(button("Pause All"), undefined);
  await dom.act(() => button("Resume All")!.click());
  assert.ok(button("Pause All"));
});

test("Recently Deleted names the item and only deletes after choosing the destructive action", async t => {
  const dom = await createDomHarness();
  const original = globalThis.fetch;
  t.after(async () => { await dom.cleanup(); globalThis.fetch = original; });
  const { ConfirmDialogHost } = await import("../web-local/src/ui/feedback.js");
  const { RecentlyDeletedPane } = await import("../web-local/src/components/modals/RecentlyDeletedPane.js");
  const { buildFixtureRecentlyDeleted } = await import("../web-local/src/fixtures/settings-fixture.js");
  const data = buildFixtureRecentlyDeleted();
  const entry = data.entries.find(item => !item.held)!;
  let failRefresh = true;
  const writes: string[] = [];
  globalThis.fetch = (async (input, init) => {
    if (init?.method === "DELETE") { writes.push(String(input)); return Response.json({}); }
    if (writes.length && failRefresh) return Response.json({ error: "Couldn’t reload deleted items." }, { status: 409 });
    return Response.json({ ...data, entries: writes.length ? [] : [entry] });
  }) as typeof fetch;
  await dom.render(createElement("div", null, createElement(RecentlyDeletedPane), createElement(ConfirmDialogHost)));
  const remove = () => [...dom.container.querySelectorAll("button")].find(button => button.textContent === "Delete Now");
  await dom.waitFor(() => Boolean(remove()));
  const ask = async () => { remove()!.focus(); await dom.act(() => remove()!.click()); };
  await ask();
  const dialog = () => dom.container.querySelector<HTMLElement>('[role="dialog"]')!;
  assert.ok(dialog().textContent!.includes(entry.name));
  assert.match(dialog().textContent!, /cannot be undone/);
  assert.equal(document.activeElement?.textContent, "Cancel");
  await dom.press("Escape");
  await dom.settle();
  assert.deepEqual(writes, []);
  assert.equal(document.activeElement, remove());
  await ask();
  await dom.act(() => [...dialog().querySelectorAll("button")].find(button => button.textContent === "Delete Now")!.click());
  const retry = () => [...dom.container.querySelectorAll("button")].find(item => item.textContent === "Try Again");
  await dom.waitFor(() => Boolean(retry()));
  assert.ok(dom.container.querySelector('[role="status"]')?.textContent?.includes(entry.name));
  failRefresh = false;
  await dom.act(() => retry()!.click());
  await dom.waitFor(() => dom.container.textContent!.includes("No recently deleted items."));
  assert.deepEqual(writes, [`/api/settings/recently-deleted/${entry.id}`]);
});

test("Command Line in a browser can show and copy the Skill", async t => {
  const dom = await createDomHarness();
  t.after(() => dom.cleanup());
  const { CommandLinePane } = await import("../web-local/src/components/modals/CommandLinePane.js");
  const writes: string[] = [];
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: async (text: string) => { writes.push(text); } } });
  await dom.render(createElement(CommandLinePane));
  const button = (text: string) => [...dom.container.querySelectorAll("button")].find(item => item.textContent === text);
  assert.equal(button("Add to Terminal"), undefined);
  await dom.act(() => button("Show Skill")!.click());
  const instructions = dom.container.querySelector('[aria-label="The skill file"]')!.textContent;
  assert.match(instructions!, /amplefile context/);
  await dom.act(() => button("Copy Skill")!.click());
  assert.deepEqual(writes, [instructions]);
});

test("AI Providers follows an install, retries a failure, cancels sign-in and refreshes on focus", async t => {
  const dom = await createDomHarness();
  const { AiProvidersPane } = await import("../web-local/src/components/panes/AiProvidersPane.js");
  const original = globalThis.fetch;
  t.after(async () => { await dom.cleanup(); globalThis.fetch = original; });
  let installed = false;
  let signedIn = false;
  let setup: { id: string; action: string; phase: string; percent?: number } | undefined;
  const actions: unknown[] = [];
  const terminal: unknown[] = [];
  Object.defineProperty(window, "ampleFileDesktop", { configurable: true, value: {
    api: {},
    openHarnessTerminal: async (app: string, action: string) => { terminal.push([app, action]); },
  } });
  let tick: (() => void) | undefined;
  // Drive the interval the mounted pane registered, so this covers a change while the window stays focused.
  const interval = window.setInterval.bind(window);
  window.setInterval = ((handler: TimerHandler, timeout?: number) => {
    if (typeof handler === "function" && (timeout === 5000 || timeout === 2000)) tick = () => handler();
    return interval(handler, timeout);
  }) as Window["setInterval"];
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const path = String(input);
    if (path.includes("/api/events")) return new Response(new ReadableStream({ start(controller) {
      init?.signal?.addEventListener("abort", () => controller.close(), { once: true });
    } }));
    if (path.includes("/api/agent/auth")) return Response.json({ providers: [] });
    if (path.includes("/api/agent/apps/setup")) {
      const request = JSON.parse(String(init?.body));
      actions.push(request);
      setup = request.action === "cancel" ? undefined : { id: "attempt", action: request.action, phase: "working" };
      return Response.json({});
    }
    if (path.includes("/api/agent/apps")) return Response.json({ harnesses: [{
      id: "codex", name: "Codex", installed, ready: signedIn, signedIn, models: signedIn ? [{ id: "model" }] : [], setup,
    }, {
      id: "copilot", name: "GitHub Copilot", installed: true, ready: false, signedIn: false, models: [],
    }] });
    throw new Error("Unexpected request");
  }) as typeof fetch;
  await dom.render(createElement(AiProvidersPane));
  const copilot = () => document.querySelector<HTMLElement>('[data-harness-id="copilot"]');
  await dom.waitFor(() => copilot()?.querySelector("button")?.textContent === "Sign In");
  assert.equal(copilot()!.closest("details"), null);
  await dom.act(() => copilot()!.querySelector("button")!.click());
  assert.match(copilot()!.textContent!, /Continue in Terminal\./);
  assert.deepEqual(terminal, [["copilot", "signIn"]]);
  assert.deepEqual(actions, []);
  const row = () => document.querySelector<HTMLElement>('[data-harness-id="codex"]')!;
  const button = () => row()?.querySelector("button");
  const click = async (label: string) => {
    await dom.waitFor(() => button()?.textContent === label);
    await dom.act(() => button()!.click());
  };
  await click("Install");
  assert.deepEqual(actions[0], { app: "codex", action: "install" });
  await dom.waitFor(() => button()?.textContent === "Cancel");
  setup!.percent = 42;
  await dom.act(() => tick!());
  await dom.waitFor(() => Boolean(row().textContent?.includes("Installing… 42%")));
  setup!.phase = "failed";
  await dom.act(() => tick!());
  await dom.waitFor(() => row().querySelector('[role="alert"]')?.textContent === "Installation failed.");
  await click("Try Again");
  assert.deepEqual(actions[1], actions[0]);
  installed = true; setup = undefined;
  await dom.act(() => tick!());
  await click("Sign In");
  assert.deepEqual(actions[2], { app: "codex", action: "signIn" });
  assert.match(row().textContent!, /OpenAI’s sign-in page lists AmpleFile Engine, which connects Codex to your ChatGPT plan/);
  await click("Cancel");
  assert.deepEqual(actions[3], { app: "codex", action: "cancel", id: "attempt" });
  signedIn = true;
  await dom.act(() => { window.dispatchEvent(new window.Event("focus")); });
  await dom.waitFor(() => Boolean(row().textContent?.includes("Ready")));
  assert.equal(button(), null);
  assert.match(row().textContent!, /Uses a ChatGPT account/);
});

test("fixture setup goes from Install to Sign In to Ready without contacting a provider", async t => {
  const dom = await createDomHarness("http://localhost/?fixture=connected-folder&ai=none");
  const { AiProvidersPane } = await import("../web-local/src/components/panes/AiProvidersPane.js");
  const original = globalThis.fetch;
  const starts: string[] = [];
  globalThis.fetch = (async () => { starts.push("request"); throw new Error("Unexpected fixture request"); }) as typeof fetch;
  t.after(async () => { await dom.cleanup(); globalThis.fetch = original; });
  const now = t.mock.method(Date, "now", () => 1000);
  await dom.render(createElement(AiProvidersPane, { fixtureMode: true }));
  const row = () => document.querySelector('[data-harness-id="codex"]')!;
  const click = async (label: string) => {
    const button = row().querySelector("button")!;
    assert.equal(button.textContent, label);
    await dom.act(() => button.click());
  };
  await click("Install");
  assert.match(row().textContent!, /Installing… 0%/);
  now.mock.mockImplementation(() => 5200);
  const focus = () => dom.act(() => { window.dispatchEvent(new window.Event("focus")); });
  await focus();
  assert.match(row().textContent!, /Installing… 42%/);
  await click("Cancel"); await click("Install");
  now.mock.mockImplementation(() => 16000);
  await focus(); await click("Sign In");
  assert.match(row().textContent!, /Signing in…/);
  now.mock.mockImplementation(() => 22000);
  await focus();
  assert.match(row().textContent!, /Ready/);
  assert.equal(row().querySelector("button"), null);
  const others = document.querySelector('[data-harness-id="pi"]')!.closest(".harness-other-apps")!;
  assert.equal(others.querySelector("button[aria-expanded]")!.getAttribute("aria-expanded"), "false", "Pi waits under Other AI Agent Apps until installed");
  assert.deepEqual(starts, []);
});
