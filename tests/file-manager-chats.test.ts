import assert from "node:assert/strict";
import test from "node:test";
import { createElement, Fragment } from "react";
import { createFileManagerHarness, type ApiAnswer } from "./support/file-manager.js";
import type { ConnectedFolderSummary, ConversationSummary } from "../web-local/src/types.js";

const folders = ["Studio", "Garden"].map(name => ({ id: name.toLowerCase(), name, connectedFolderRoot: `/tmp/${name}`,
  location: { kind: "local", storage: "linked" } } as ConnectedFolderSummary));
const summary = (id: string, title: string, day: number): ConversationSummary => ({
  id, title, updatedAt: `2026-11-${String(day).padStart(2, "0")}T12:00:00Z`,
});
const studio = [summary("shared", "Studio plans", 4), summary("proof", "Proof the booklet", 11), summary("prints", "Pick the prints", 3),
  summary("labels", "Print labels", 5), summary("frame", "Choose frames", 1)];
const garden = [summary("shared", "Garden beds", 8), summary("watering", "Watering schedule", 10), summary("soil", "Soil delivery", 2)];
const base = "/api/connected-folders";
const folderTab = (id: string, path = "") => ({ location: { place: { kind: "connected-folder", id }, path } });

async function mount(t: test.TestContext, options: { api?: ApiAnswer; storage?: Record<string, string>; fixture?: boolean } = {}) {
  const harness = await createFileManagerHarness(t, (path, init) => {
    const override = options.api?.(path, init);
    if (override !== undefined) return override;
    if (path === base + "/studio/conversations") return { conversations: studio };
    if (path === base + "/garden/conversations") return { conversations: garden };
    if (path === base + "/activity") return { running: [], questions: [] };
    if (path.includes("?page=")) return { messages: [], before: null, transcriptRevision: "1" };
    if (path.endsWith("/work")) return { work: null };
    if (path.startsWith("/api/agent/status")) return { status: { ready: true, configured: true } };
    if (path.startsWith("/api/agent/composer")) return { composer: null };
    if (path.endsWith("/automations")) return { automations: [] };
    if (path.endsWith("/suggestions")) return { suggestions: [] };
    if (path === "/api/standard-folders") return { folders: [] };
    if (path.includes("/tree")) return { tree: [] };
    if (path.includes("/recents")) return { recents: [] };
  });
  const { dom } = harness;
  const kept = new Map(Object.entries(options.storage ?? {}));
  Object.defineProperty(window, "localStorage", { configurable: true, value: {
    getItem: (key: string) => kept.get(key) ?? null, setItem: (key: string, value: string) => kept.set(key, value), removeItem: (key: string) => kept.delete(key),
  } });
  const { ToastHost, ConfirmDialogHost, showToast } = await import("../web-local/src/ui/feedback.js");
  const fixture = options.fixture ? (await import("../web-local/src/fixtures/connected-folder-fixture.js")).buildConnectedFolderFixture() : null;
  const render = () => dom.render(createElement(Fragment, null, createElement(harness.module.FileManagerView, {
    connectedFolder: fixture?.connectedFolders[0] ?? folders[0]!, connectedFolders: fixture?.connectedFolders ?? folders, agent: { ready: true, configured: true } as never, fixture,
    onSwitchConnectedFolder() {}, onOpenSettings() {}, onRefreshBootstrap: async () => {}, onCreateConnectedFolder() {}, onOpenFolder() {},
    onError: message => { if (message) showToast({ text: message, tone: "error" }); },
  }), createElement(ToastHost), createElement(ConfirmDialogHost)));
  await render();
  const section = () => dom.container.querySelector<HTMLElement>('nav section[aria-label="Chats"]');
  const rows = () => [...section()!.querySelectorAll<HTMLButtonElement>('li button[title]:first-child')];
  const row = (title: string) => rows().find(button => button.title.startsWith(title + " —"))!;
  const button = (text: string, root: ParentNode = dom.container) => [...root.querySelectorAll("button")].find(item => item.textContent === text)!;
  const click = (item: HTMLButtonElement) => dom.act(() => item.click());
  const titleButton = () => dom.container.querySelector<HTMLButtonElement>('aside button[aria-haspopup="menu"]')!;
  const sendHint = (type: string) => dom.act(() => harness.streams.get("/api/amplefile-agent/control-events")!.onmessage?.({ data: JSON.stringify({ type }) }));
  return { ...harness, section, rows, row, button, click, titleButton, sendHint, reopen: async () => { await dom.render(null); await render(); } };
}

test("the sidebar orders and labels attention, expands in place, and remembers a folded section", async t => {
  const view = await mount(t, {
    storage: { "amplefile.connected-folder.chat-attention.v1": JSON.stringify(["garden:soil"]) },
    api: path => path === base + "/activity" ? {
      running: [{ connectedFolderId: "garden", conversationId: "shared" }],
      questions: [{ connectedFolderId: "studio", conversationId: "prints" }],
    } : undefined,
  });
  const titles = () => view.rows().map(item => item.title);
  const six = ["Pick the prints — Studio · Asked You a Question", "Soil delivery — Garden · New Reply", "Garden beds — Garden · Working",
    "Proof the booklet — Studio", "Watering schedule — Garden", "Print labels — Studio"];
  assert.deepEqual(titles(), six);
  for (const item of view.rows()) assert.ok(item.querySelector(".fm-ic-folder.is-tinted"));
  await view.click(view.button("Show All"));
  assert.deepEqual(titles(), [...six, "Studio plans — Studio", "Choose frames — Studio"]);
  await view.click(view.button("Show Less"));
  assert.deepEqual(titles(), six);
  const disclosure = () => view.section()!.querySelector<HTMLButtonElement>("button[aria-expanded]")!;
  await view.click(disclosure());
  assert.equal(view.rows().length, 0);
  assert.match(disclosure().textContent!, /Chats\s*2/);
  await view.reopen();
  assert.equal(disclosure().getAttribute("aria-expanded"), "false");
  assert.match(disclosure().textContent!, /2/);
  await view.click(disclosure());
  assert.deepEqual(titles(), six);
});

test("one click reuses a folder tab at its subfolder or takes the front tab to the root; the title menu stays folder-scoped", async t => {
  const view = await mount(t, { storage: {
    "amplefile.file-manager.tabs.v1": JSON.stringify({ tabs: [folderTab("studio"), folderTab("garden", "Seeds")], active: 0 }),
    "amplefile.file-manager.panel.v1": "false",
  } });
  const tabs = () => [...view.dom.container.querySelectorAll<HTMLElement>('[aria-label="Folder Tabs"] [role="tab"]')];
  const listReads = () => view.requests.filter(req => req.path.endsWith("/conversations")).length;
  assert.equal(listReads(), 2);
  await view.click(view.row("Garden beds"));
  assert.deepEqual(tabs().map(tab => [tab.textContent, tab.getAttribute("aria-selected")]), [["Studio", "false"], ["Seeds", "true"]]);
  assert.equal(view.titleButton().textContent, "Garden beds");
  assert.equal(view.row("Garden beds").getAttribute("aria-current"), "page");
  assert.ok(view.requests.some(req => req.path === base + "/garden/conversations/shared?page=latest"));
  assert.ok(!view.requests.some(req => req.path === base + "/studio/conversations/shared?page=latest"));
  await view.click(view.titleButton());
  const menu = view.dom.container.querySelector('[role="menu"]')!;
  assert.deepEqual([...menu.querySelectorAll("button")].map(button => button.textContent), ["New Chat", "Watering schedule", "Garden beds", "Soil delivery"]);
  assert.equal(menu.querySelector('[aria-checked="true"]')?.textContent, "Garden beds");
  await view.dom.press("ArrowDown");
  assert.equal(document.activeElement?.textContent, "Watering schedule");
  await view.dom.press("Escape");
  assert.ok(document.activeElement === view.titleButton());
  await view.click(view.titleButton());
  await view.click(view.button("Watering schedule", view.dom.container.querySelector('[role="menu"]')!));
  assert.equal(view.titleButton().textContent, "Watering schedule");
  await view.dom.settle();
  assert.ok(document.activeElement === view.titleButton());
  assert.equal(listReads(), 2);
  await view.click(view.dom.container.querySelector<HTMLButtonElement>('button[aria-label="Back to Info"]')!);
  assert.equal(document.activeElement?.getAttribute("role"), "tab");
  assert.equal(document.activeElement?.textContent, "Info");
  await view.click(view.button("Recents"));
  assert.ok(!view.section()!.querySelector('[aria-label="New Chat"]'));
  await view.click(view.row("Garden beds"));
  assert.deepEqual(tabs().map(tab => tab.textContent), ["Studio", "Garden"]);
  assert.equal(tabs()[1]!.getAttribute("aria-selected"), "true");
  const reply = () => view.dom.container.querySelector<HTMLTextAreaElement>('.fm-tab-chat:not([hidden]) textarea[aria-label="Message Worker"]')!;
  await view.dom.act(() => {
    Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, "value")!.set!.call(reply(), "Remember the soil test");
    reply().dispatchEvent(new Event("input", { bubbles: true }));
  });
  await view.click(view.row("Watering schedule"));
  await view.click(view.row("Proof the booklet"));
  await view.click(view.row("Garden beds"));
  assert.equal(reply().value, "Remember the soil test");
  assert.ok(!view.requests.some(req => req.path.endsWith("/abort")));
  await view.click(view.section()!.querySelector<HTMLButtonElement>('[aria-label="New Chat"]')!);
  await view.dom.waitFor(() => document.activeElement?.getAttribute("placeholder") === "Work in Garden");
});

test("a reply that lands while its Chat panel is hidden stays unread until it is shown", async t => {
  let running = true;
  const view = await mount(t, { api: path => path === base + "/activity" ? {
    running: running ? [{ connectedFolderId: "studio", conversationId: "proof" }] : [],
  } : undefined });
  await view.click(view.row("Proof the booklet"));
  const toggle = view.dom.container.querySelector<HTMLButtonElement>('[aria-label="Show or hide the panel"]')!;
  await view.click(toggle);
  running = false;
  await view.sendHint("activity");
  await view.dom.waitFor(() => view.row("Proof the booklet").textContent!.includes("New Reply"));
  assert.equal(view.row("Proof the booklet").getAttribute("aria-current"), null);
  await view.click(toggle);
  assert.equal(view.row("Proof the booklet").getAttribute("aria-current"), "page");
  assert.ok(!view.row("Proof the booklet").textContent!.includes("New Reply"));
});

test("rename and delete retain a refused Chat, show the server’s message, and target its own folder", async t => {
  let busy = true;
  const target = base + "/garden/conversations/shared";
  const view = await mount(t, { api: (path, options) => {
    if (path !== target) return;
    if (busy) throw new Error(options.method === "PATCH" ? "Wait for the current turn to finish." : "Finish or stop this Chat's outstanding work before deleting it.");
    if (options.method === "PATCH") return { conversation: { ...garden[0], title: "Planting plan" } };
    if (options.method === "DELETE") return { deleted: { conversationId: "shared" } };
  } });
  const dialog = () => document.querySelector<HTMLElement>('[role="dialog"]')!;
  const actions = (title: string) => view.click(view.section()!.querySelector<HTMLButtonElement>(`[aria-label="Actions for ${title} in Garden"]`)!);
  await view.dom.act(() => view.row("Garden beds").dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true })));
  await view.click(view.button("Rename…"));
  await view.dom.act(() => {
    const input = dialog().querySelector("input")!;
    Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value")!.set!.call(input, "Planting plan");
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await view.click(view.button("Rename", dialog()));
  assert.match(dialog().textContent!, /Wait for the current turn to finish/);
  assert.ok(view.row("Garden beds"));
  busy = false;
  await view.click(view.button("Rename", dialog()));
  await view.dom.waitFor(() => Boolean(view.row("Planting plan")));
  assert.deepEqual(view.requests.filter(req => req.method === "PATCH").map(req => [req.path, req.body]), [[target, { title: "Planting plan" }], [target, { title: "Planting plan" }]]);
  await actions("Planting plan");
  await view.click(view.button("Delete…"));
  assert.match(dialog().textContent!, /Planting plan.*Garden.*Recently Deleted/);
  await view.click(view.button("Cancel", dialog()));
  assert.ok(!view.requests.some(req => req.method === "DELETE"));
  busy = true;
  await actions("Planting plan");
  await view.click(view.button("Delete…"));
  await view.click(view.button("Delete", dialog()));
  assert.match(view.dom.container.textContent!, /Finish or stop this Chat's outstanding work/);
  assert.ok(view.row("Planting plan"));
  busy = false;
  await view.click(view.row("Planting plan"));
  await actions("Planting plan");
  await view.click(view.button("Delete…"));
  await view.click(view.button("Delete", dialog()));
  assert.ok(!view.row("Planting plan"));
  assert.ok(!view.titleButton());
  assert.deepEqual(view.requests.filter(req => req.method === "DELETE").map(req => req.path), [target, target]);
});

test("the sidebar omits Chats when every Connected Folder has an empty list", async t => {
  const view = await mount(t, { api: path => path.endsWith("/conversations") ? { conversations: [] } : undefined });
  assert.ok(!view.section());
});

test("the preview shows the three activity states with the owning folder’s own glyph and opens the sample transcript offline", async t => {
  const view = await mount(t, { fixture: true });
  assert.deepEqual(view.rows().slice(0, 3).map(button => button.title), [
    "Choose the shower tile — Bathroom remodel · Asked You a Question",
    "Compare contractor estimates — Home projects · New Reply",
    "Compare JR Pass options — Japan trip · Working",
  ]);
  const home = [...view.dom.container.querySelectorAll<HTMLButtonElement>('[aria-labelledby="fm-connected-folders-heading"] button')].find(item => item.textContent?.startsWith("Home projects"))!;
  const glyph = (item: HTMLElement) => item.querySelector<HTMLElement>(".fm-ic-folder")!;
  const unread = view.row("Compare contractor estimates");
  assert.ok(glyph(home).querySelector(".fm-folder-symbol"));
  assert.equal(glyph(unread).outerHTML, glyph(home).outerHTML);
  await view.click(unread);
  assert.match(view.dom.container.querySelector(".message-list")!.textContent!, /cabinetry/);
  assert.ok(!view.row("Compare contractor estimates").textContent!.includes("New Reply"));
  assert.ok(!view.requests.some(request => request.path.includes("/conversations")));
});
