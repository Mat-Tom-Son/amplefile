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
  await dom.act(() => [...document.querySelectorAll("#settings-panel-ai-models button")].find((button) => button.textContent === "Open AI Providers")!.dispatchEvent(new window.MouseEvent("click", { bubbles: true })));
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

test("Settings exposes Customize Connected Folder back navigation only for that entry path", async (t) => {
  const dom = await createDomHarness();
  t.after(() => dom.cleanup());
  HTMLElement.prototype.scrollIntoView = () => {};
  window.matchMedia = (() => ({ matches: false, addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;
  let returns = 0;
  const props = { connectedFolder, fixtureMode: true, destination: { page: "ai-models" as const },
    updateStatus: null, onClose: () => {} };
  await dom.render(createElement(DesktopSettingsModal, props));
  assert.equal(document.querySelector('[aria-label="Back to Customize Connected Folder"]'), null);
  await dom.render(createElement(DesktopSettingsModal, { ...props, onBackToCustomization: () => { returns += 1; } }));
  const back = document.querySelector<HTMLButtonElement>('[aria-label="Back to Customize Connected Folder"]')!;
  assert.equal(back.parentElement, document.getElementById('settings-title')!.parentElement!.parentElement, "the button sits beside the Settings title");
  await dom.act(() => back.click());
  assert.equal(returns, 1);
  await dom.render(createElement(DesktopSettingsModal, props));
  assert.equal(document.querySelector('[aria-label="Back to Customize Connected Folder"]'), null, "a later ordinary Settings entry has no back button");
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
  await dom.act(() => document.querySelector<HTMLButtonElement>('[role="option"][data-provider="google"]')!.click());
  assert.equal(imageModel().dataset.provider, "google");
  await dom.act(() => imageModel().click());
  await dom.act(() => document.querySelector<HTMLButtonElement>('[role="option"][data-model-id="automatic"]')!.click());
  assert.equal(imageModel().dataset.provider, "amplefile");

  const buttons = () => [...document.querySelectorAll<HTMLButtonElement>("button")];
  const providers = buttons().find((button) => button.textContent === "Open AI Providers")!;
  providers.focus();
  await dom.act(() => providers.click());
  assert.equal(document.activeElement?.id, "settings-tab-ai-providers");
  await dom.act(() => buttons().find((button) => button.textContent === "Check Again")!.click());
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
