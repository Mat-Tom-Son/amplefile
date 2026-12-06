import assert from "node:assert/strict";
import test from "node:test";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { dumpCssFixture, findCssBrowser } from "./support/css-browser.js";
import { applicationAppearanceVariables, builtInAppearancePresets, defaultApplicationAppearance } from "../src/shared/application-appearance.js";
import { wcagContrast } from "../src/shared/connected-folder-appearance.js";
import { ApiError } from "../web-local/src/lib/api.js";
import { createElement, Fragment } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { HarnessMark } from "../web-local/src/components/chat/HarnessMark.js";
import { createFileManagerHarness, type ApiAnswer } from "./support/file-manager.js";
import type { ConnectedFolderCustomizationMap, ConnectedFolderSummary, ConversationSummary } from "../web-local/src/types.js";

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

async function mount(t: test.TestContext, options: { api?: ApiAnswer; storage?: Record<string, string>; fixture?: boolean; folders?: ConnectedFolderSummary[]; customizations?: ConnectedFolderCustomizationMap } = {}) {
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
  const connectedFolders = fixture?.connectedFolders ?? options.folders ?? folders;
  const render = () => dom.render(createElement(Fragment, null, createElement(harness.module.FileManagerView, {
    connectedFolder: connectedFolders[0]!, connectedFolders, agent: { ready: true, configured: true } as never, fixture,
    appearance: options.customizations && { version: 2, revision: 1, customizations: options.customizations },
    onSwitchConnectedFolder() {}, onOpenSettings() {}, onRefreshBootstrap: async () => {}, onCreateConnectedFolder() {}, onOpenFolder() {},
    onError: message => { if (message) showToast({ text: message, tone: "error" }); },
  }), createElement(ToastHost), createElement(ConfirmDialogHost)));
  await render();
  const section = () => dom.container.querySelector<HTMLElement>('nav section[aria-label="Chats"]');
  const rows = () => [...section()!.querySelectorAll<HTMLButtonElement>('li button.fm-sidebar-item[title]')].filter(button => !button.closest('[inert]'));
  const row = (title: string) => rows().find(button => button.title.startsWith(title + " —"))!;
  const button = (text: string, root: ParentNode = dom.container) => [...root.querySelectorAll("button")].find(item => item.textContent === text)!;
  const click = (item: HTMLButtonElement) => dom.act(async () => { item.click(); });
  const titleButton = () => dom.container.querySelector<HTMLButtonElement>('aside button[aria-haspopup="menu"]')!;
  const sendHint = (type: string) => dom.act(() => harness.streams.get("/api/amplefile-agent/control-events")!.onmessage?.({ data: JSON.stringify({ type }) }));
  return { ...harness, section, rows, row, button, click, titleButton, sendHint, reopen: async () => { await dom.render(null); await render(); } };
}

for (const fresh of [false, true]) {
  test(`a refused Send in ${fresh ? "a new" : "an existing"} Chat opens AI setup and keeps the words in its composer`, async t => {
    const view = await mount(t, { api(path, options) {
      if (options.method === "POST" && path.endsWith("/conversations")) return { conversation: summary("new-chat", "New Chat", 12) };
      if (options.method === "POST" && path.endsWith("/messages")) throw new ApiError(409, "Connect Your AI.", "connect_ai_required");
    } });
    let asked = 0;
    const { onConnectAiRequested } = await import("../web-local/src/lib/connect-ai.js");
    t.after(onConnectAiRequested(complete => { asked++; complete(false); }));
    await view.click(fresh ? view.section()!.querySelector<HTMLButtonElement>('[aria-label="New Chat"]')! : view.row("Garden beds"));
    const field = view.dom.container.querySelector(fresh ? 'input[aria-label="Message the Worker"]' : "textarea")!;
    const prototype = fresh ? window.HTMLInputElement.prototype : window.HTMLTextAreaElement.prototype;
    await view.dom.act(() => {
      Object.getOwnPropertyDescriptor(prototype, "value")!.set!.call(field, "Keep these words.");
      field.dispatchEvent(new window.Event("input", { bubbles: true }));
    });
    await view.click(view.dom.container.querySelector<HTMLButtonElement>(fresh ? "button.fm-send" : '[aria-label="Send Message"]')!);
    const eventPath = base + (fresh ? "/studio/conversations/new-chat/events" : "/garden/conversations/shared/events");
    await view.dom.waitFor(() => Boolean(view.streams.get(eventPath)?.onopen));
    await view.dom.act(() => view.streams.get(eventPath)!.onopen!());
    await view.dom.waitFor(() => asked === 1);
    assert.equal(view.dom.container.querySelector("textarea")?.value, "Keep these words.");
    assert.ok(!view.dom.container.textContent?.includes("Response Failed"));
  });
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
  assert.deepEqual(view.rows().slice(0, 4).map(row => row.querySelector(".fm-chat-detail")?.textContent),
    ["Question · Studio", "New Reply · Garden", "Working · Garden", "Studio"]);
  assert.equal(view.rows()[0]!.getAttribute("aria-label"), six[0]);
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

test("opening an unread Chat updates it in place until both pointer and focus leave Chats", async t => {
  const view = await mount(t, { storage: { "amplefile.connected-folder.chat-attention.v1": JSON.stringify(["garden:soil"]) } });
  const unread = view.row("Soil delivery");
  const names = () => view.rows().map(row => row.querySelector(".fm-chat-name")?.textContent);
  const initial = names();
  const pointer = (inside: boolean) => view.dom.act(() => {
    unread.dispatchEvent(new MouseEvent(inside ? "pointerover" : "pointerout", { bubbles: true }));
  });
  await pointer(true);
  await view.click(unread);
  assert.equal(unread.querySelector(".fm-chat-detail")?.textContent, "Garden");
  assert.equal(unread.querySelector(".fm-chat-badge"), null);
  assert.deepEqual(names(), initial);

  await view.dom.act(() => unread.focus());
  await pointer(false);
  await view.dom.act(() => view.button("Show All").focus());
  assert.deepEqual(names(), initial);
  await pointer(true);
  await view.dom.act(() => view.titleButton().focus());
  assert.deepEqual(names(), initial);
  await pointer(false);
  assert.equal(view.rows()[0], view.row("Proof the booklet"));
  assert.ok(!view.rows().includes(unread), "the read Chat now falls below the first six");
});

test("keyboard focus holds the order through arrivals, deletions and status changes", async t => {
  let chats = studio;
  let question = "prints";
  const view = await mount(t, { folders: [folders[0]!], api: path => {
    if (path.endsWith("/conversations")) return { conversations: chats };
    if (path.endsWith("/activity")) return { running: [], questions: [{ connectedFolderId: "studio", conversationId: question }] };
  } });
  const first = view.row("Pick the prints");
  await view.dom.act(() => first.focus());
  chats = [...studio.filter(chat => chat.id !== "labels"), summary("paper", "Choose paper", 18)];
  question = "paper";
  await view.sendHint("connected-folders");
  await view.dom.waitFor(() => view.row("Choose paper")?.querySelector(".fm-chat-status")?.textContent === "Question");
  assert.deepEqual(view.rows().map(row => row.querySelector(".fm-chat-name")?.textContent),
    ["Pick the prints", "Proof the booklet", "Studio plans", "Choose frames", "Choose paper"]);
  assert.equal(first.querySelector(".fm-chat-status"), null);
  await view.dom.act(() => view.button("Recents").focus());
  assert.equal(view.rows()[0], view.row("Choose paper"));
});

test("one click reuses a folder tab at its subfolder or takes the front tab to the root; the title menu stays folder-scoped", async t => {
  const view = await mount(t, { customizations: { garden: { iconName: "wrench", color: "#0f8a8a" } }, storage: {
    "amplefile.file-manager.tabs.v1": JSON.stringify({ tabs: [folderTab("studio"), folderTab("garden", "Seeds")], active: 0 }),
    "amplefile.file-manager.panel.v1": "false",
  } });
  const tabs = () => [...view.dom.container.querySelectorAll<HTMLElement>('[aria-label="Folder Tabs"] [role="tab"]')];
  assert.ok(tabs()[0]!.querySelector(".fm-ic-folder.is-tinted"));
  assert.equal(tabs()[1]!.querySelector<HTMLElement>(".fm-folder-identity.has-symbol")?.style.getPropertyValue("--fm-symbol-color"), "#0f8a8a");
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

test("preview Chats show bare symbols or tinted folders with activity badges and open the sample transcript offline", async t => {
  const view = await mount(t, { fixture: true });
  assert.deepEqual(view.rows().slice(0, 4).map(button => button.title), [
    "Plan the weekend work — Home projects · Asked You a Question",
    "Compare contractor estimates — Home projects · Asked You a Question",
    "Choose the shower tile — Bathroom remodel · Asked You a Question",
    "Compare JR Pass options — Japan trip · Working",
  ]);
  const home = [...view.dom.container.querySelectorAll<HTMLButtonElement>('[aria-labelledby="fm-connected-folders-heading"] button')].find(item => item.textContent?.startsWith("Home projects"))!;
  const unread = view.row("Compare contractor estimates");
  assert.ok(home.querySelector(".fm-ic-folder.is-tinted .fm-folder-symbol"));
  for (const [row, status, color] of [[unread, "question", "#0d74ce"], [view.row("Choose the shower tile"), "question", "#0f8a8a"]] as const) {
    const symbol = row.querySelector<HTMLElement>(".fm-folder-identity.has-symbol");
    assert.equal(symbol?.style.getPropertyValue("--fm-symbol-color"), color);
    assert.ok(symbol.querySelector(`.fm-chat-badge.is-${status}`));
    assert.equal(row.querySelector(".fm-ic-folder"), null);
  }
  const running = view.row("Compare JR Pass options");
  const plain = running.querySelector<HTMLElement>(".fm-folder-identity > .fm-ic-folder.is-tinted");
  assert.equal(plain?.style.getPropertyValue("--fold-base"), "#6550b9");
  assert.equal(plain?.childElementCount, 0);
  assert.ok(running.querySelector(".fm-folder-identity > .fm-chat-badge.is-running"));
  await view.click(unread);
  assert.match(view.dom.container.querySelector(".message-list")!.textContent!, /cabinetry/);
  assert.ok(!view.row("Compare contractor estimates").textContent!.includes("New Reply"));
  assert.ok(!view.requests.some(request => request.path.includes("/conversations")));
});

test("each app draws its own monochrome mark, named for the app and model", () => {
  const paths = new Set<string>();
  for (const [harness, app] of [["claudeAgent", "Claude Code"], ["codex", "Codex"], ["antigravity", "Antigravity"],
    ["copilot", "GitHub Copilot"], ["Pi", "Pi"]]) {
    const html = renderToStaticMarkup(createElement(HarnessMark, { harness, model: "Model" }));
    assert.match(html, new RegExp(`aria-label="Runs on ${app}"`));
    assert.match(html, new RegExp(`title="${app} · Model"`));
    assert.match(html, /fill="currentColor"/);
    paths.add(/ d="([^"]+)"/.exec(html)![1]!);
  }
  assert.equal(paths.size, 5);
  assert.equal(renderToStaticMarkup(createElement(HarnessMark, { harness: "unknown" })), "");
});

test("new and past Chats show the app their chosen model runs on", async t => {
  const view = await mount(t, { api(path) {
    if (path.startsWith("/api/agent/composer")) return { composer: {
      model: { provider: "pi", id: "model", name: "My Model" }, thinkingLevel: "off", thinkingLevels: [],
    } };
    if (path.includes("/shared?page=")) return { messages: [
      { id: "reply", role: "assistant", content: "Saved reply", createdAt: "2026-10-01T12:00:00Z" },
    ], before: null, transcriptRevision: "1" };
  } });
  await view.click(view.row("Garden beds"));
  assert.match(view.dom.container.querySelector(".message-list")!.textContent!, /Saved reply/);
  assert.equal(view.dom.container.querySelector<HTMLElement>('aside .fm-ph [aria-label="Runs on Pi"]')?.title, "Pi · My Model");
  await view.click(view.row("Watering schedule"));
  assert.equal(view.dom.container.querySelector<HTMLElement>('aside .fm-ph [aria-label="Runs on Pi"]')?.title, "Pi · My Model");
});

test("the header follows the chosen model, and a past Chat with no chosen model keeps its last turn's app", async t => {
  const chat = { ...garden[0]!, turnModel: { provider: "copilot", model: "gpt-5.5" } };
  const view = await mount(t, { api(path) {
    if (path === base + "/garden/conversations") return { conversations: [chat] };
    if (path.includes("?page=")) return { messages: [
      { id: "reply", role: "assistant", content: "Saved reply", createdAt: chat.updatedAt },
    ], before: null, transcriptRevision: "1" };
  } });
  await view.click(view.row("Garden beds"));
  const mark = () => view.dom.container.querySelector<HTMLElement>('aside .fm-ph [role="img"]');
  assert.equal(mark()?.title, "GitHub Copilot · GPT-5.5");
  const model = { provider: "codex", id: "gpt-6.2-astra", name: "GPT-6.2 Astra" };
  const stream = view.streams.get(base + "/garden/conversations/shared/events")!;
  await view.dom.act(() => stream.onmessage?.({ data: JSON.stringify({ type: "runtime", conversationId: "shared", runtime: {
    model, isStreaming: true, thinkingLevel: "off", usage: { contextTokens: null, contextWindow: null, contextPercent: null, totalTokens: null },
  } }) }));
  assert.equal(mark()?.title, "Codex · GPT-6.2 Astra");
});

test("a parent Chat collects its single and multiple choices before sending one answer", async t => {
  const view = await mount(t, { fixture: true });
  const title = "Plan the weekend work";
  assert.equal(view.titleButton().textContent, title);
  const form = view.dom.container.querySelector<HTMLFormElement>("form.work-question")!;
  assert.match(form.textContent!, /Which day should I plan for/);
  assert.match(form.textContent!, /Which projects should I include/);
  await view.click(view.button("Sunday", form));
  assert.equal(view.button("Send Answer", form).disabled, true);
  await view.click(view.button("Kitchen", form));
  await view.click(view.button("Garden", form));
  await view.click(view.button("Send Answer", form));
  assert.equal(view.dom.container.querySelector("form.work-question"), null);
  assert.match(view.row(title).textContent!, /Working/);
});

test("both Chat lists fold children independently and open the selected child's work", async t => {
  const view = await mount(t, { fixture: true });
  const title = "Compare contractor estimates";
  const disclosure = (root: ParentNode) => root.querySelector<HTMLButtonElement>(`button[aria-label$="Children of ${title}"]`)!;
  const detail = () => view.dom.container.querySelector<HTMLElement>('[aria-label="Subagent Work"]')!;
  await view.click(disclosure(view.section()!));
  await view.click(view.row("Compare Prices"));
  await view.click(disclosure(view.section()!));
  assert.equal(view.titleButton().textContent, "Compare Prices");
  assert.equal(view.dom.container.querySelector<HTMLElement>('aside .fm-ph [aria-label="Runs on Codex"]')?.title, "Codex · GPT-6.2 Astra");
  assert.match(detail().querySelector(".message.user")!.textContent!, /Compare the two contractor estimates/);
  assert.equal(detail().querySelector(".message.assistant strong")?.textContent, "cabinetry allowances");
  assert.match(detail().querySelector('[aria-label="Turn Steps"]')!.textContent!, /Read Estimates/);
  assert.match(detail().querySelector("form label")!.textContent!, /Should the comparison include sales tax/);
  assert.equal(detail().querySelector(".composer"), null);
  assert.match(detail().textContent!, /Follow up in the parent Chat/);
  assert.equal(disclosure(view.section()!).getAttribute("aria-expanded"), "false");
  await view.click(disclosure(view.section()!));
  const prices = view.row("Compare Prices");
  assert.equal(prices.querySelector(".fm-chat-detail")?.textContent, "Question · GPT-6.2 Astra");
  assert.match(prices.getAttribute("aria-label")!, /Codex/);
  assert.equal(prices.querySelector(".fm-folder-identity"), null);
  await view.click(view.row("Check the Scope"));
  assert.equal(view.titleButton().textContent, "Check the Scope");
  assert.match(detail().querySelector(".child-meta")!.textContent!, /Done.*Claude Code · Sonnet 5 · 9s/);
  await view.click(view.button(title, detail()));
  assert.equal(detail(), null);
  const turn = view.dom.container.querySelector<HTMLElement>(".message-list .work-steps:has(.child-work-row)")!;
  const toggle = turn.querySelector<HTMLButtonElement>("button[aria-expanded]")!;
  assert.match(toggle.textContent!, /4 Child Chats/);
  await view.click(toggle);
  assert.equal(toggle.getAttribute("aria-expanded"), "false");
  await view.click(toggle);
  const rows = turn.querySelectorAll<HTMLButtonElement>(".child-work-row");
  assert.equal(rows.length, 4);
  assert.match(rows[0]!.getAttribute("aria-label")!, /Check the Scope · Claude Code · Sonnet 5 · Done · 9s/);
  await view.click(rows[0]!);
  assert.equal(view.titleButton().textContent, "Check the Scope");
  await view.click(view.dom.container.querySelector<HTMLButtonElement>('aside [aria-label="Back to Parent Chat"]')!);
  assert.equal(view.titleButton().textContent, title);
  await view.click(view.titleButton());
  const menu = view.dom.container.querySelector('[role="menu"]')!;
  assert.equal(disclosure(menu).getAttribute("aria-expanded"), "false");
  assert.equal(menu.textContent!.includes("Summarize Allowances"), false);
  await view.click(disclosure(menu));
  const child = [...menu.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"]')].find(button => button.textContent?.includes("Summarize Allowances"))!;
  assert.match(child.textContent!, /Done · GPT-6.2 Astra/);
  assert.match(child.getAttribute("aria-label")!, /Codex/);
  await view.click(child);
  assert.equal(view.titleButton().textContent, "Summarize Allowances");
  await view.click(disclosure(view.section()!));
  assert.ok(!view.row("Compare Prices"));
  assert.match(view.row(title).textContent!, /Question/);
  await view.click(disclosure(view.section()!));
  await view.click(view.row("Compare Prices"));
  await view.click(view.button("Include Tax", detail()));
  assert.equal(detail().querySelector("form"), null);
  assert.match(detail().querySelector(".child-meta")!.textContent!, /Working.*Codex/);
  assert.equal(view.row("Compare Prices").querySelector(".fm-chat-detail")?.textContent, "Working · GPT-6.2 Astra");
  await view.click(view.button(title, detail()));
  await view.click(view.row("Compare Prices"));
  assert.equal(detail().querySelector("form"), null);
});

test("a large Chat family keeps nested assignments distinct and submits a complete answer on retry", async t => {
  const title = "Review the estimates";
  const children = Array.from({ length: 12 }, (_, i) => ({
    path: ["compare-" + i], title: "Review allowance " + (i + 1), harness: "Claude Code", model: "Sonnet 5", status: "Done",
  }));
  const last = children.at(-1)!;
  const nested = { path: [...last.path, "tax"], title: "Compare all of the regional sales taxes in the contractor estimates",
    harness: "Codex", model: "gpt-6.2-astra", status: "Question" };
  const chat = { ...summary("estimate", title, 1), children: [...children, nested] };
  const nestedRoute = base + "/studio/conversations/estimate/children?child=compare-11&child=tax";
  const attempts: unknown[] = [];
  const task = { id: "tax", threadId: "thread-tax", origin: "app_owned", title: nested.title, harness: "Codex",
    model: nested.model, status: "waiting", startedAt: Date.now() - 9000, completedAt: null };
  const prompt = "Compare each region.";
  const view = await mount(t, { folders: [folders[0]!], api: (path, init) => {
    if (path.endsWith("/conversations")) return { conversations: [chat] };
    if (path === nestedRoute && init.method === "POST") {
      attempts.push(init.body);
      if (attempts.length === 1) throw new Error("Could not deliver the answer.");
      return { answered: true };
    }
    if (path === nestedRoute) return {
      child: task, prompt, children: [], earlier: "first",
      steps: [{ id: "prompt", title: "Message", text: prompt }, { id: "reply", title: "Reply", text: "The **rate** varies by region." }],
      questions: attempts.length === 2 ? [] : [{ requestId: "regions", questions: [
        { id: "locations", question: "Which regions?", multiSelect: true, required: true, minSelections: 2, options: [
          { label: "North", value: "north-id" }, { label: "South", value: "south-id" }, { label: "West", value: "west-id" },
        ] },
        { id: "note", question: "What should I include?", options: [], initialAnswer: "  Include exemptions.\n" },
      ] }],
    };
    if (path === nestedRoute + "&before=first") return { earlier: null, steps: [{ id: "prompt", title: "Message", text: prompt }] };
    if (path.endsWith("children?child=compare-11")) return { child: { ...task, id: "compare-11", title: last.title },
      prompt: "Compare both quotes.", children: [task], steps: [], questions: [] };
  } });
  const show = (name: string) => view.section()!.querySelector<HTMLButtonElement>(`[aria-label="Show Children of ${name}"]`)!;
  await view.click(show(title));
  assert.equal(view.rows().length, 13);
  await view.click(show(last.title));
  assert.equal(view.rows().length, 14);
  assert.equal(view.row(nested.title).querySelector(".fm-chat-detail")?.textContent, "Question · GPT-6.2 Astra");
  await view.click(view.row(nested.title));
  const detail = () => view.dom.container.querySelector<HTMLElement>('[aria-label="Subagent Work"]')!;
  assert.equal(view.titleButton().textContent, nested.title);
  assert.equal(detail().querySelector(".child-breadcrumb")?.textContent, last.title);
  await view.click(view.button("Load Earlier Messages", detail()));
  assert.equal(detail().querySelectorAll(".message.user").length, 1);
  assert.equal(detail().querySelector(".message.assistant strong")?.textContent, "rate");
  const choice = (label: string) => view.button(label, detail());
  await view.click(choice("North"));
  assert.equal(choice("Send Answer").disabled, true);
  await view.click(choice("South"));
  assert.equal(choice("Send Answer").disabled, false);
  await view.click(choice("Send Answer"));
  assert.match(detail().querySelector('[role="alert"]')!.textContent!, /Could not deliver/);
  assert.equal(choice("North").getAttribute("aria-pressed"), "true");
  await view.click(choice("Send Answer"));
  const expected = { requestId: "regions", answers: { locations: ["north-id", "south-id"], note: "  Include exemptions.\n" } };
  assert.deepEqual(attempts, [expected, expected]);
  assert.equal(detail().querySelector("form"), null);
  await view.click(view.button(last.title, detail()));
  assert.equal(view.titleButton().textContent, last.title);
  assert.equal(detail().querySelector(".child-breadcrumb")?.textContent, title);
  await view.click(detail().querySelector<HTMLButtonElement>(".child-work-row")!);
  assert.equal(view.titleButton().textContent, nested.title);
  const back = () => view.dom.container.querySelector<HTMLButtonElement>('aside [aria-label="Back to Parent Chat"]')!;
  await view.click(back());
  await view.click(back());
  assert.equal(view.titleButton().textContent, title);
  assert.equal(detail(), null);
});

test("Chat and menu exits preserve the outgoing view and both motion preferences clear it immediately", async t => {
  const view = await mount(t, { fixture: true });
  const disclosure = view.section()!.querySelector<HTMLButtonElement>('[aria-label="Show Children of Compare contractor estimates"]')!;
  await view.click(disclosure);
  await view.click(view.row("Compare Prices"));
  await view.click(disclosure);
  const { startExitMotion } = await import("../web-local/src/lib/motion.js");
  const device = Object.assign(new window.EventTarget(), { matches: false });
  Object.defineProperty(window, "matchMedia", { configurable: true, value: () => device });
  // jsdom has no animation clock. Hold effects in flight until the registry cancels them.
  const running = new Set<Element>();
  Object.defineProperty(Element.prototype, "animate", { configurable: true, value(this: Element) {
    const { promise, reject } = Promise.withResolvers<void>();
    running.add(this);
    return { finished: promise, cancel: () => { running.delete(this); reject(); } };
  } });
  const dispose = startExitMotion();
  try {
    // The seventh Chat enters as a visible Chat leaves. Its arrival must not
    // suppress the deleted row's exit or expose a seventh interactive row.
    const idle = view.rows()[3]!;
    await view.dom.act(() => idle.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true })));
    await view.click(view.button("Delete…"));
    await view.click(view.button("Delete", document.querySelector('[role="dialog"]')!));
    const leaving = view.section()!.querySelector<HTMLElement>('li[data-exit-ghost]');
    assert.equal(leaving?.querySelector("button")?.title, idle.title);
    assert.equal(view.rows().length, 6);
    assert.ok(!view.rows().some(row => row.title === idle.title));

    const parentBack = view.dom.container.querySelector<HTMLButtonElement>('aside [aria-label="Back to Parent Chat"]')!;
    await view.click(parentBack);
    const departingChild = view.dom.container.querySelector('[data-exit-ghost="chat"]')!;
    assert.ok(departingChild.hasAttribute("inert") && departingChild.querySelector(".child-breadcrumb"));
    const parentTurn = view.dom.container.querySelector<HTMLElement>('.fm-tab-chat:not([inert]) .child-parent-chat:not([hidden])')!;
    await view.click(parentTurn.querySelector<HTMLButtonElement>('.child-work-row[aria-label^="Compare Prices"]')!);
    assert.equal(view.titleButton().textContent, "Compare Prices");
    assert.ok(view.dom.container.querySelector('[data-exit-ghost="chat"] .child-parent-chat:not([hidden])'));

    for (const preference of ["system", "app"]) {
      device.matches = false;
      document.documentElement.dataset.appearanceMotion = "system";
      await view.click(view.row("Compare contractor estimates"));
      const transcript = view.dom.container.querySelector<HTMLElement>(".fm-tab-chat:not([hidden], [inert]) .message-list")!;
      transcript.scrollTop = 50;
      await view.click(view.titleButton());
      assert.equal(view.titleButton().getAttribute("aria-expanded"), "true");
      await view.click(view.button("Plan this weekend", view.dom.container.querySelector('[role="menu"]')!));
      const outgoing = view.dom.container.querySelector<HTMLElement>('[data-exit-ghost="chat"]')!;
      assert.ok(outgoing.hasAttribute("inert") && outgoing.getAttribute("aria-hidden") === "true");
      assert.match(outgoing.textContent!, /cabinetry/);
      assert.equal(outgoing.querySelector(".message-list")!.scrollTop, 50);
      assert.equal(view.titleButton().textContent, "Plan this weekend");
      assert.equal(view.titleButton().getAttribute("aria-expanded"), "false");
      assert.ok(view.dom.container.querySelector('[data-exit-ghost="menu"]'));
      assert.equal(view.dom.container.querySelectorAll('[role="menu"]').length, 0);

      await view.click(view.row("Choose the shower tile"));
      assert.equal(view.dom.container.querySelectorAll('[data-exit-ghost="chat"]').length, 1);
      assert.match(view.dom.container.querySelector('[data-exit-ghost="chat"]')!.textContent!, /hardware store/);
      await view.dom.act(() => {
        if (preference === "app") document.documentElement.dataset.appearanceMotion = "reduce";
        else { device.matches = true; device.dispatchEvent(new window.Event("change")); }
      });
      assert.equal(running.size, 0);
      assert.equal(view.dom.container.querySelectorAll("[data-exit-ghost]").length, 0);
      await view.click(view.row("Compare contractor estimates"));
      await view.click(view.titleButton());
      await view.dom.press("Escape");
      assert.equal(running.size, 0);
      assert.equal(view.dom.container.querySelectorAll("[data-exit-ghost]").length, 0);
    }
  } finally { dispose(); }
});

test("Chat rows fit their status and overlay their actions, and a long menu fits a 1280 × 800 window", async t => {
  const browser = await findCssBrowser();
  if (!browser) { t.skip("Chromium is required to verify row and menu geometry."); return; }
  const longTitle = "Compare the contractor’s estimates for all the proposed bathroom finishes and fittings";
  const titles = ["Choose the shower tile", longTitle];
  const chats = Array.from({ length: 30 }, (_, i) => summary(String(i), titles[i] ?? `Design ${i}`, 1));
  const view = await mount(t, {
    folders: [{ ...folders[0]!, name: "Bathroom remodel" }],
    customizations: { studio: { iconName: "wrench", color: "#0f8a8a" } },
    storage: { "amplefile.connected-folder.chat-attention.v1": JSON.stringify(["studio:1"]) },
    api: path => {
      if (path.endsWith("/conversations")) return { conversations: chats };
      if (path.endsWith("/activity")) return {
        running: [{ connectedFolderId: "studio", conversationId: "2" }],
        questions: [{ connectedFolderId: "studio", conversationId: "0" }],
      };
    },
  });
  await view.click(view.row(titles[0]!));
  await view.click(view.titleButton());
  assert.deepEqual([...view.dom.container.querySelectorAll('[role="menu"] .fm-chat-status')].map(status => status.textContent),
    ["Question", "New Reply", "Working"]);
  const scratch = await mkdtemp(join(tmpdir(), "amplefile-chat-layout-"));
  t.after(() => rm(scratch, { recursive: true, force: true }));
  const path = join(scratch, "layout.html");
  const sheets = ["brand.css", "styles.css", "components/file-manager/file-manager.css", "application-appearance.css", "motion.css"]
    .map(file => `<link rel="stylesheet" href="${pathToFileURL(resolve("web-local/src", file)).href}">`).join("");
  const appearances = builtInAppearancePresets.flatMap(preset => (["light", "dark"] as const).map(mode => ({
    mode, palette: preset.palette, variables: applicationAppearanceVariables({ ...defaultApplicationAppearance, ...preset }, mode),
  })));
  await writeFile(path, `<!doctype html><html data-theme="light" data-appearance-palette="original" data-appearance-motion="reduce">
    <head>${sheets}</head><body><main class="app-shell layout-file-manager">${view.dom.container.querySelector(".fm-shell")!.outerHTML}</main>
    <pre id="result">pending</pre><script>
    const q = selector => document.querySelector(selector), shell = q('.fm-shell'), row = q('.fm-chat-row');
    const folder = row.querySelector('.fm-chat-folder'), detail = row.querySelector('.fm-chat-detail');
    const more = row.querySelector('.fm-chat-more'), title = row.querySelector('.fm-chat-name');
    const symbol = row.querySelector('.fm-folder-identity.has-symbol'), corner = row.querySelector('.fm-chat-badge');
    const statuses = [...q('.fm-chat-list').querySelectorAll('.fm-chat-status')];
    // Even Reduce Motion can leave a sub-millisecond CSS transition on the sidebar.
    function settleTransitions() {
      for (const animation of document.getAnimations()) if (animation instanceof CSSTransition) animation.finish();
    }
    const sizes = [168,228,360].map(width => {
      shell.style.setProperty('--fm-sidebar-width', width + 'px');
      settleTransitions();
      const statusesFit = statuses.every(status => {
        const range = document.createRange();
        range.selectNodeContents(status);
        const text = range.getBoundingClientRect(), line = status.closest('.fm-chat-detail'), bounds = line.getBoundingClientRect();
        const folderBounds = line.querySelector('.fm-chat-folder').getBoundingClientRect();
        return range.getClientRects().length === 1 && text.left >= bounds.left && text.right <= folderBounds.left
          && folderBounds.right <= bounds.right + 0.5 && text.bottom <= bounds.bottom + 0.5;
      });
      const fullTitle = title.scrollWidth <= title.clientWidth, fullFolder = folder.scrollWidth <= folder.clientWidth;
      const before = title.getBoundingClientRect(), hidden = getComputedStyle(more).opacity === '0' && getComputedStyle(title).maskImage === 'none';
      const slot = symbol.getBoundingClientRect(), badge = corner.getBoundingClientRect();
      const iconFits = slot.width === 18 && before.left - slot.right === 8
        && badge.left > slot.left && badge.right > slot.right && badge.right < before.left && badge.bottom > slot.bottom;
      more.focus();
      const after = title.getBoundingClientRect(), action = more.getBoundingClientRect();
      const overlays = getComputedStyle(more).opacity === '1' && getComputedStyle(title).maskImage.includes('linear-gradient')
        && action.width >= 24 && action.left < before.right && before.right <= action.right
        && after.x === before.x && after.y === before.y && after.width === before.width && after.height === before.height;
      more.blur();
      return {iconFits, statusesFit, fullFolder, fullTitle, hidden, overlays, ellipsis:getComputedStyle(folder).textOverflow === 'ellipsis'};
    });
    const menu = q('[role="menu"]'), name = [...menu.querySelectorAll('.fm-chat-name')].find(item => item.title === ${JSON.stringify(longTitle)});
    const menuFits = menu.offsetHeight <= 440 && menu.scrollHeight > menu.clientHeight && menu.offsetWidth <= 420
      && menu.scrollWidth === menu.clientWidth && name.scrollWidth > name.clientWidth && name.title === name.textContent;
    const ctx = document.createElement('canvas').getContext('2d');
    function pixel(...colors) {
      ctx.clearRect(0,0,1,1);
      for (const color of colors) { ctx.fillStyle=color; ctx.fillRect(0,0,1,1); }
      return '#' + Array.from(ctx.getImageData(0,0,1,1).data).slice(0,3).map(c=>c.toString(16).padStart(2,'0')).join('');
    }
    const reduced = [getComputedStyle(row),getComputedStyle(q('.fm-chat-list'),'::before'),getComputedStyle(menu)]
      .every(style => style.animationName === 'none' && style.transitionProperty === 'none');
    document.documentElement.dataset.appearanceMotion = 'system';
    const moreFades = matchMedia('(prefers-reduced-motion: reduce)').matches || getComputedStyle(more).transitionProperty.split(', ').includes('opacity');
    document.documentElement.dataset.appearanceMotion = 'reduce';
    const contrasts = ${JSON.stringify(appearances)}.map(({mode,palette,variables}) => {
      const root = document.documentElement;
      Object.assign(root.dataset,{theme:mode,appearancePalette:palette});
      root.style.colorScheme = mode;
      for (const [name,value] of Object.entries(variables)) root.style.setProperty(name,value);
      settleTransitions();
      const bg = pixel(getComputedStyle(shell).backgroundColor,getComputedStyle(q('.fm-sidebar')).backgroundColor,
        getComputedStyle(q('.fm-chat-list'),'::before').backgroundColor,getComputedStyle(shell).getPropertyValue('--fm-hover'));
      const badge = getComputedStyle(q('.fm-chat-badge'));
      const symbolInks = ['#0f8a8a', '#ffffff', '#000000', '#00ff00', '#0000ff'].map(color => {
        symbol.style.setProperty('--fm-symbol-color', color);
        return pixel(getComputedStyle(symbol).color);
      });
      return {mode,palette,bg,symbolInks,title:pixel(getComputedStyle(title).color),detail:pixel(getComputedStyle(detail).color),
        statuses:statuses.map(status=>pixel(getComputedStyle(status).color)),
        badge:pixel(badge.backgroundColor),question:pixel(badge.color)};
    });
    q('#result').textContent=JSON.stringify({sizes,menuFits,contrasts,reduced,moreFades});
    </script></body></html>`);
  const page = await dumpCssFixture(browser, path, { profile: join(scratch, "profile"), extraArgs: ["--window-size=1280,800"] });
  const { sizes, menuFits, contrasts, reduced, moreFades } = JSON.parse(/<pre id="result">([^<]*)<\/pre>/.exec(page)![1]!);
  assert.ok(sizes.every((v: { iconFits: boolean }) => v.iconFits), "the symbol keeps the icon gutter and its corner badge clears the title");
  assert.ok(sizes.every((v: { statusesFit: boolean }) => v.statusesFit), "every status fits before the folder");
  assert.ok(sizes[0].ellipsis && !sizes[0].fullFolder && sizes[2].fullFolder, "only the folder takes the ellipsis as the sidebar narrows");
  assert.ok(sizes[1].fullTitle, "Choose the shower tile fits at the default sidebar width");
  assert.ok(sizes.every((v: { hidden: boolean; overlays: boolean }) => v.hidden && v.overlays), "actions overlay the text on focus without moving it");
  assert.ok(menuFits, "the Chat menu scrolls vertically and truncates the long title");
  assert.ok(reduced, "Reduce Motion settles the rows, selection, and menu");
  assert.ok(moreFades, "the actions button keeps its opacity transition in the desktop cascade");
  assert.equal(contrasts.length, 10);
  for (const { mode, palette, bg, symbolInks, title, detail, statuses, badge, question } of contrasts) {
    assert.ok(new Set(symbolInks).size >= 4, "symbols retain distinct folder colors");
    for (const ink of symbolInks) assert.ok(wcagContrast(ink, bg) >= 3, `${palette} ${mode}: symbol ${ink} on ${bg}`);
    assert.equal(new Set(statuses).size, 3, "the three status words use distinct colors");
    for (const [ink, ground] of [[title, bg], [detail, bg], ...statuses.map((color: string) => [color, bg]), [question, badge]]) {
      assert.ok(wcagContrast(ink, ground) >= 4.6, `${palette} ${mode}: ${ink} on ${ground}`);
    }
  }
});
