import assert from "node:assert/strict";
import test from "node:test";
import { createElement } from "react";
import { createFileManagerHarness, type ApiAnswer } from "./support/file-manager.js";
import type { ConnectedFolderSummary } from "../web-local/src/types.js";

// The Action menu, a Connected Folder's right-click menu, and the Set Up for
// Me card, in the real file manager window (jsdom, a mocked local API).
const lab = { id: "lab", name: "Lab", connectedFolderRoot: "/tmp/lab", location: { storage: "linked" } } as ConnectedFolderSummary;
const garden = { id: "garden", name: "Garden", connectedFolderRoot: "/tmp/garden", location: { storage: "managed" } } as ConnectedFolderSummary;
const answer = (path: string) => {
  if (path.startsWith("/api/agent/status")) return { status: { ready: true, configured: true } };
  if (path.startsWith("/api/agent/composer")) return { composer: null };
  if (path === "/api/standard-folders") return { folders: [] };
  if (path.includes("/tree")) return { tree: [] };
  if (path.endsWith("/automations")) return { automations: [] };
  if (path.endsWith("/conversations")) return { conversations: [] };
  if (path === "/api/connected-folders/activity") return { running: [] };
  if (path.endsWith("/suggestions")) return { suggestions: [] };
  if (path.includes("/history/checkpoints")) return { checkpoints: [] };
  return undefined;
};

async function mountWindow(t: Parameters<typeof createFileManagerHarness>[0], extra: Record<string, unknown> = {}, desktop?: unknown, storage?: Record<string, string>, reply: ApiAnswer = answer) {
  const harness = await createFileManagerHarness(t, reply);
  if (storage) {
    // What the window remembers between launches: here, that the panel was hidden or left on History.
    const kept = new Map(Object.entries(storage));
    Object.defineProperty(window, "localStorage", { configurable: true, value: { getItem: (key: string) => kept.get(key) ?? null, setItem: (key: string, value: string) => { kept.set(key, value); }, removeItem: (key: string) => { kept.delete(key); } } });
  }
  if (desktop) {
    const scope = window as unknown as { ampleFileDesktop?: unknown };
    scope.ampleFileDesktop = desktop;
    t.after(() => { delete scope.ampleFileDesktop; });
  }
  const switched: string[] = [];
  const props = {
    connectedFolder: lab, connectedFolders: [lab, garden], agent: { ready: true, configured: true } as never, fixture: null,
    onSwitchConnectedFolder(next: ConnectedFolderSummary) { switched.push(next.id); }, onOpenSettings() {}, onRefreshBootstrap: async () => {}, onCreateConnectedFolder() {}, onOpenFolder() {}, onError() {},
  };
  const render = (more: Record<string, unknown> = {}) => harness.dom.render(createElement(harness.module.FileManagerView, { ...props, ...extra, ...more }));
  await render();
  const { container } = harness.dom;
  await harness.dom.waitFor(() => Boolean(container.querySelector("nav.fm-sidebar")));
  return {
    ...harness, container, render, switched,
    toolbar: () => container.querySelector<HTMLElement>(".fm-toolbar")!,
    menuItems: () => [...container.querySelectorAll<HTMLElement>('.fm-menu > *')].map((item) => item.getAttribute("role") === "menuitem" ? item.textContent : "—"),
    menuItem: (label: string) => [...container.querySelectorAll<HTMLButtonElement>('.fm-menu [role="menuitem"]')].find((item) => item.textContent === label)!,
    chatTitle: () => container.querySelector(".fm-panel.is-chat .fm-ph-t")?.textContent ?? null,
    sidebarItem: (name: string) => [...container.querySelectorAll<HTMLButtonElement>(".fm-sidebar-item")].find((item) => item.textContent?.includes(name))!,
  };
}

test("the Action menu reads Customize and Organize, then Disconnect, and the toolbar has no Organize", async (t) => {
  const view = await mountWindow(t);
  assert.equal([...view.toolbar().querySelectorAll("button")].some((item) => /Organize/.test(item.textContent ?? "") || item.getAttribute("title") === "Organize"), false, "Organize left the toolbar");
  await view.dom.act(() => view.toolbar().querySelector<HTMLButtonElement>('[aria-label="Action"]')!.click());
  assert.deepEqual(view.menuItems(), ["Customize Connected Folder", "Organize", "—", "Disconnect…"]);
  assert.doesNotMatch(view.container.textContent ?? "", /Just the Look|Set Up for Me/);

  // Organize opens the panel's Chat with the message the toolbar button sent.
  await view.dom.act(async () => { view.menuItem("Organize").click(); });
  assert.equal(view.container.querySelector(".fm-menu"), null);
  await view.dom.waitFor(() => view.chatTitle() === "Organize this folder.");
  assert.deepEqual(view.switched, [], "the folder shown is already the one asked about");
});

test("reopening the panel does not replay the Organize send request", async (t) => {
  const view = await mountWindow(t);
  const starts = () => view.requests.filter(request => request.method === "POST" && request.path === "/api/connected-folders/lab/conversations").length;
  const panelToggle = view.toolbar().querySelector<HTMLButtonElement>('[aria-label="Show or hide the panel"]')!;
  await view.dom.act(() => view.toolbar().querySelector<HTMLButtonElement>('[aria-label="Action"]')!.click());
  await view.dom.act(() => view.menuItem("Organize").click());
  await view.dom.waitFor(() => starts() === 1);

  await view.dom.act(() => panelToggle.click());
  assert.equal(view.container.querySelector("aside.fm-panel"), null);
  await view.dom.act(() => panelToggle.click());
  assert.ok(view.container.querySelector(".fm-panel.is-chat"));
  await view.dom.act(async () => { await new Promise(resolve => setTimeout(resolve, 0)); });
  assert.equal(starts(), 1);
});

test("a one-shot send that cannot create its Chat comes back as a draft after reopening", async (t) => {
  const create = Promise.withResolvers<never>();
  const path = "/api/connected-folders/lab/conversations";
  const view = await mountWindow(t, {}, undefined, {}, (url, options) => url === path && options.method === "POST" ? create.promise : answer(url));
  const starts = () => view.requests.filter((request) => request.path === path && request.method === "POST").length;
  const toggle = view.toolbar().querySelector<HTMLButtonElement>('[aria-label="Show or hide the panel"]')!;
  await view.dom.act(() => view.toolbar().querySelector<HTMLButtonElement>('[aria-label="Action"]')!.click());
  await view.dom.act(() => view.menuItem("Organize").click());
  await view.dom.waitFor(() => starts() === 1);
  await view.dom.act(() => toggle.click());
  assert.equal(view.container.querySelector("aside.fm-panel"), null);
  await view.dom.act(() => { create.reject(new Error("Could not create the Chat")); });
  await view.dom.act(() => toggle.click());
  const composer = () => view.container.querySelector<HTMLTextAreaElement>('textarea[aria-label="Message Worker"]');
  await view.dom.waitFor(() => composer()?.value === "Organize this folder.");
  assert.match(view.container.textContent ?? "", /Could not create the Chat/);
  assert.equal(starts(), 1);
});

test("a Connected Folder's right-click menu offers the same, names a managed one's deletion, and Organize goes to that Connected Folder first", async (t) => {
  const view = await mountWindow(t, { agent: { configured: false } }, undefined, undefined, (path) => {
    if (path.startsWith("/api/agent/status")) return { status: { ready: path.endsWith("=garden"), configured: path.endsWith("=garden") } };
    return answer(path);
  });
  await view.dom.act(() => { view.sidebarItem("Garden").dispatchEvent(new window.MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 40, clientY: 200 })); });
  // From the sidebar it starts with Open in New Tab.
  assert.deepEqual(view.menuItems(), ["Open in New Tab", "Customize Connected Folder", "Organize", "—", "Delete Connected Folder…"]);
  await view.dom.act(async () => { view.menuItem("Organize").click(); });
  assert.deepEqual(view.switched, ["garden"], "the Chat belongs to the Connected Folder the menu was opened for");
});

test("the native menu is asked for Organize, never for Set Up for Me or a look, and its Organize starts the same Chat", async (t) => {
  const requests: Array<{ actions: Record<string, boolean> }> = [];
  const view = await mountWindow(t, {}, {
    desktop: true, app: { name: "AmpleFile", version: "0", platform: "darwin", iconUrl: "" }, shell: {},
    connectedFolder: { revealFolder: async () => {}, popupHeaderMenu: async (request: { actions: Record<string, boolean> }) => { requests.push(request); return "organize"; } },
  });
  await view.dom.act(async () => { view.toolbar().querySelector<HTMLButtonElement>('[aria-label="Action"]')!.click(); });
  assert.equal(requests.length, 1);
  assert.deepEqual(requests[0]!.actions, { newChat: false, customize: true, organize: true, reveal: true, manage: false, remove: true, removeDeletes: false });
  assert.equal(view.container.querySelector(".fm-menu"), null, "the Mac shows its own menu");
  await view.dom.waitFor(() => view.chatTitle() === "Organize this folder.");
});

test("Set Up for Me is offered once, on a card after a folder is connected, with one offer", async (t) => {
  const closed: string[] = [];
  const view = await mountWindow(t, { setUpOffers: ["garden"], onCloseSetUpOffer: (id: string) => { closed.push(id); } });
  const card = () => view.container.querySelector<HTMLElement>(".fm-setup-offer");
  assert.equal(card(), null, "the card belongs to the Connected Folder that was connected, not the one shown");

  // The folder just connected is the one shown: its card is at the top of Info.
  await view.render({ setUpOffers: ["lab"], onCloseSetUpOffer: (id: string) => { closed.push(id); } });
  const info = view.container.querySelector<HTMLElement>("aside.fm-panel .fm-pane")!;
  assert.equal(info.firstElementChild, card());
  assert.equal(card()!.getAttribute("aria-label"), "Set up Lab");
  assert.deepEqual([...card()!.querySelectorAll("button")].map((item) => item.textContent), ["Set Up for Me", "No Thanks"]);
  assert.doesNotMatch(view.container.textContent ?? "", /Just the Look/);

  // Set Up for Me closes the offer for good and starts the Chat the set-up Skill answers.
  await view.dom.act(async () => { card()!.querySelector<HTMLButtonElement>(".is-primary")!.click(); });
  assert.deepEqual(closed, ["lab"]);
  await view.dom.waitFor(() => view.chatTitle() === "Set Up for Me");
});

test("with no AI connected, Set Up for Me asks for it first and the card stays until the message goes", async (t) => {
  const closed: string[] = [];
  const view = await mountWindow(t, { setUpOffers: ["lab"], onCloseSetUpOffer: (id: string) => { closed.push(id); }, agent: { configured: false } }, undefined, undefined, (path) => path.startsWith("/api/agent/status") ? { status: { ready: false, configured: false } } : answer(path));
  const { onConnectAiRequested } = await import("../web-local/src/lib/connect-ai.js");
  const asked: Array<(connected: boolean) => void> = [];
  const stop = onConnectAiRequested((then) => { if (then) asked.push(then); });
  await view.dom.act(async () => { view.container.querySelector<HTMLButtonElement>(".fm-setup-offer .is-primary")!.click(); });
  assert.equal(asked.length, 1, "Set Up AI comes first");
  assert.deepEqual(closed, [], "backing out of it leaves the offer where it was");
  assert.equal(view.chatTitle(), null);
  // AI is connected: the message goes and the offer closes.
  await view.dom.act(async () => { asked[0]!(true); });
  await view.dom.waitFor(() => closed.length === 1);
  assert.deepEqual(closed, ["lab"]);
  await view.dom.waitFor(() => view.chatTitle() === "Set Up for Me");
  stop();
});

test("No Thanks closes the offer, and a folder connected while the window is open brings its card into view", async (t) => {
  const closed: string[] = [];
  const onCloseSetUpOffer = (id: string) => { closed.push(id); };
  const view = await mountWindow(t, { setUpOffers: [], onCloseSetUpOffer });
  const toggle = view.toolbar().querySelector<HTMLButtonElement>('[aria-label="Show or hide the panel"]')!;
  await view.dom.act(() => toggle.click());
  assert.equal(view.container.querySelector("aside.fm-panel"), null);

  await view.render({ setUpOffers: ["lab"], onCloseSetUpOffer });
  const card = view.container.querySelector<HTMLElement>("aside.fm-panel .fm-setup-offer");
  assert.ok(card, "the panel opens on Info with the card");
  const decline = [...card.querySelectorAll("button")].find((item) => item.textContent === "No Thanks")!;
  await view.dom.act(() => decline.click());
  assert.deepEqual(closed, ["lab"]);
  await view.render({ setUpOffers: [], onCloseSetUpOffer });
  assert.equal(view.container.querySelector(".fm-setup-offer"), null);
  assert.equal(view.container.querySelector(".fm-panel.is-chat"), null, "declining sends nothing to the Worker");
});

test("a newly connected folder shows its card even when the panel was hidden or left on History", async (t) => {
  // The window appears with the offer already made, moments after the folder was connected.
  const hidden = await mountWindow(t, { setUpOffers: ["lab"], newSetUpOffers: ["lab"] }, undefined, { "amplefile.file-manager.panel.v1": "false", "amplefile.file-manager.panel-tab.v1": '"history"' });
  await hidden.dom.waitFor(() => Boolean(hidden.container.querySelector("aside.fm-panel .fm-setup-offer")));
  assert.equal(hidden.container.querySelector('aside.fm-panel [role="tab"][aria-selected="true"]')?.textContent, "Info");
});


test("the Action menu skips separators with the arrow keys and returns Escape to its button", async t => {
  const view = await mountWindow(t);
  const trigger = view.toolbar().querySelector<HTMLButtonElement>('[aria-label="Action"]')!;
  const press = (key: string) => view.dom.act(() => {
    document.activeElement!.dispatchEvent(new window.KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
  });
  await view.dom.act(() => trigger.click());
  assert.equal(document.activeElement?.textContent, "Customize Connected Folder");
  await press("ArrowUp");
  assert.equal(document.activeElement?.textContent, "Disconnect…");
  await press("ArrowUp");
  assert.equal(document.activeElement?.textContent, "Organize");
  await press("Escape");
  assert.equal(view.container.querySelector('[role="menu"]'), null);
  assert.equal(document.activeElement, trigger);
});

test("Info shows the folder’s Automation switches open, remembers closing them, and confirms a change", async t => {
  let enabled = false;
  let unavailable = true;
  const calls: string[] = [];
  const view = await mountWindow(t, {}, {
    automations: {
      enableTemplate: async (id: string, template: string) => { calls.push(`${id}/${template}`); enabled = true; },
    },
  }, undefined, path => {
    if (!path.endsWith("/automations")) return answer(path);
    if (unavailable) throw new Error("Temporarily unavailable");
    return { automations: enabled ? [{
      automationId: "automation-ready-organize-new-files-lab", title: "Organize New Files", state: "on", roles: [],
    }] : [] };
  });
  const heading = view.container.querySelector<HTMLButtonElement>(".fm-automations-h button")!;
  assert.equal(heading.textContent, "Automations");
  assert.equal(heading.getAttribute("aria-expanded"), "true");
  await view.dom.act(() => heading.click());
  assert.equal(heading.getAttribute("aria-expanded"), "false");
  await view.dom.act(() => heading.click());
  await view.dom.waitFor(() => /Temporarily unavailable/.test(view.container.querySelector('[role="alert"]')?.textContent ?? ""));
  unavailable = false;
  const retry = [...view.container.querySelectorAll("aside button")].find(button => button.textContent === "Try Again") as HTMLButtonElement;
  await view.dom.act(() => retry.click());
  await view.dom.waitFor(() => view.container.querySelectorAll('aside [role="switch"]').length > 0);
  assert.equal(heading.textContent, "Automations");
  const toggle = [...view.container.querySelectorAll<HTMLButtonElement>('aside [role="switch"]')].find(button => button.textContent === "Organize New Files")!;
  await view.dom.act(() => toggle.click());
  assert.deepEqual(calls, ["lab/organize-new-files"]);
  await view.dom.waitFor(() => toggle.getAttribute("aria-checked") === "true");
});

test("History retries a failed Changes read while the sidebar keeps its Chats", async t => {
  let failed = true;
  const view = await mountWindow(t, {}, undefined, undefined, path => {
    if (path.endsWith("/conversations")) return { conversations: [{ id: "c1", title: "Invoice review", updatedAt: "2026-09-27T12:00:00Z" }] };
    if (path.includes("/history/checkpoints") && failed) throw new Error("Disk unavailable");
    return answer(path);
  });
  const info = view.container.querySelector<HTMLButtonElement>('[role="tab"][aria-selected="true"]')!;
  await view.dom.act(() => {
    info.focus();
    info.dispatchEvent(new window.KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true, cancelable: true }));
  });
  const panel = view.container.querySelector('[role="tabpanel"]')!;
  await view.dom.waitFor(() => panel.textContent!.includes("Disk unavailable"));
  assert.equal(document.activeElement?.textContent, "History");
  assert.doesNotMatch(panel.textContent!, /Invoice review/);
  assert.ok(view.sidebarItem("Invoice review"));
  assert.doesNotMatch(panel.textContent!, /No changes yet/);
  failed = false;
  await view.dom.act(() => [...panel.querySelectorAll("button")].find(button => button.textContent === "Try Again")!.click());
  await view.dom.waitFor(() => panel.textContent!.includes("No changes yet."));
  assert.doesNotMatch(panel.textContent!, /Invoice review/);
  assert.ok(view.sidebarItem("Invoice review"));
  assert.equal(panel.querySelector('[role="alert"]'), null);
});

test("Recents retries a failed read without offering actions for the folder behind it", async t => {
  let available = false;
  const view = await mountWindow(t, {}, undefined, undefined, path => {
    if (path.includes("/search?")) return { names: [], files: [], truncated: false };
    if (path !== "/api/recents") return answer(path);
    if (!available) throw new Error("Drive unavailable");
    return { recents: [{ name: "Notes.md", path: "Notes.md", place: { kind: "connected-folder", id: "lab" }, where: "Lab" }] };
  });
  await view.dom.act(() => view.sidebarItem("Recents").click());
  const recentFiles = view.container.querySelector('[role="grid"][aria-label="Recent files"]')!;
  await view.dom.waitFor(() => recentFiles.textContent!.includes("Drive unavailable"));
  assert.doesNotMatch(recentFiles.textContent!, /Nothing has changed/);
  assert.equal(view.toolbar().querySelector('[aria-label="View"]'), null);
  assert.equal(view.toolbar().querySelector('[aria-label="Action"]'), null);
  assert.equal(view.container.querySelector("aside h2")?.textContent, "Recents");
  available = true;
  await view.dom.act(() => [...recentFiles.querySelectorAll("button")].find(button => button.textContent === "Try Again")!.click());
  await view.dom.waitFor(() => recentFiles.textContent!.includes("Notes.md"));
  const search = view.toolbar().querySelector<HTMLInputElement>('input[type="search"]')!;
  await view.dom.act(() => {
    Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value")!.set!.call(search, "Notes");
    search.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  await view.dom.waitFor(() => Boolean(view.container.querySelector('[role="grid"][aria-label="Search results"]')));
  assert.equal(view.container.querySelector("aside h2")?.textContent, "Recents");
  assert.equal(view.container.querySelector('aside [role="tablist"]'), null);
});


test("Show in Finder reveals the Connected Folder whose sidebar menu was opened", async t => {
  const revealed: string[] = [];
  const view = await mountWindow(t, {}, { app: { platform: "darwin" }, connectedFolder: { revealFolder: async (id: string) => { revealed.push(id); } } });
  await view.dom.act(() => view.sidebarItem("Garden").dispatchEvent(new window.MouseEvent("contextmenu", { bubbles: true })));
  await view.dom.act(() => view.menuItem("Show in Finder").click());
  assert.deepEqual(revealed, ["garden"]);
});

test("the folder background can open another tab at the folder shown", async t => {
  const view = await mountWindow(t);
  const grid = view.container.querySelector<HTMLElement>('[role="grid"][aria-label="Lab contents"]')!;
  await view.dom.act(() => grid.dispatchEvent(new window.MouseEvent("contextmenu", { bubbles: true })));
  assert.equal(view.menuItem("Open Folder"), undefined);
  await view.dom.act(() => view.menuItem("Open in New Tab").click());
  assert.equal(view.container.querySelectorAll('[aria-label="Folder Tabs"] [role="tab"]').length, 2);
});
