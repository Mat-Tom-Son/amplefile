import assert from "node:assert/strict";
import test, { type TestContext } from "node:test";
import { createRequire, registerHooks } from "node:module";
import { createElement } from "react";
import { measureTranscript } from "./support/transcript-layout.js";
import { createDomHarness } from "./support/dom.js";
import type { ChatMessage, ChatStreamEvent, ConversationRuntime, LocalEventStream, ConnectedFolderSummary } from "../web-local/src/types.js";

const userMessage: ChatMessage = { id: "request", role: "user", content: "Update the notes", createdAt: "2026-09-27T12:00:00Z" };

const runtime: ConversationRuntime = {
  sessionId: "chat", model: { provider: "fixture", id: "chat", name: "Fixture" },
  usage: { contextTokens: 1000, contextWindow: 10000, contextPercent: 10, totalTokens: 1000, cost: 0 },
  thinkingLevel: "off", activeTools: [], isStreaming: false, isCompacting: false, canCompact: true,
};

async function chatHarness(t: TestContext, readTranscript = async () => ({ messages: [userMessage] }), overrideApi?: (path: string, options: { method?: string; body?: unknown }) => unknown, targetConversationId: string | null = "chat") {
  const dom = await createDomHarness();
  const realApi = await import("../web-local/src/lib/api.js");
  const streams = new Map<string, LocalEventStream>();
  const api = async (path: string, options: { method?: string; body?: unknown } = {}) => {
    const url = new URL(path, "http://local");
    const overridden = overrideApi?.(path, options);
    if (overridden !== undefined) return overridden;
    if (path === "/api/connected-folders/folder/conversations") return { conversations: [{ id: "chat", title: "Notes", updatedAt: "2026-09-27T12:00:00Z" }] };
    if (url.pathname.endsWith("/conversations/removed-chat")) return { messages: [], before: null, transcriptRevision: null };
    if (url.pathname.endsWith("/conversations/chat")) return readTranscript();
    if (path.endsWith("/conversations/chat/messages")) {
      const body = options.body as { userMessageId: string; requestId: string; content: string };
      return { accepted: true, message: { ...userMessage, id: body.userMessageId, content: body.content, requestId: body.requestId } };
    }
    if (path.endsWith("/runtime")) return { runtime: null };
    if (path.endsWith("/work")) return { work: null };
    if (path.includes("/agent/catalog")) return { commands: [] };
    if (path.includes("/agent/status")) return { status: { ready: true, configured: true } };
    if (path.includes("/agent/composer")) return { composer: null };
    if (path.includes("/paths-exist")) return { links: [] };
    throw new Error(`Unexpected UI request: ${path}`);
  };
  const mocked = { ...realApi, api, createEventSource(path: string) {
    const stream: LocalEventStream = { onmessage: null, onopen: null, onerror: null, lastEventId: "", close() {} };
    streams.set(path, stream); return stream;
  } };
  const scope = globalThis as unknown as Record<string, unknown>; scope.__chatPresentationApi = mocked;
  const iconNames = Object.keys(createRequire(import.meta.url)("@fluentui/react-icons")).filter((name) => /^[A-Za-z_$][\w$]*$/.test(name));
  const hook = registerHooks({
    resolve(specifier, context, next) {
      if (specifier === "@fluentui/react-icons") return { url: "test:live-chat-icons", shortCircuit: true };
      const result = next(specifier, context);
      return result.url.endsWith("/web-local/src/lib/api.ts") ? { url: "test:live-chat-api", shortCircuit: true } : result;
    },
    load(url, context, next) {
      if (url === "test:live-chat-icons") return { format: "module", source: iconNames.map((name) => `export const ${name}=${name === "bundleIcon" ? "(filled)=>filled" : "()=>null"};`).join("\n"), shortCircuit: true };
      if (url === "test:live-chat-api") return { format: "module", source: Object.keys(mocked).map((name) =>
        `export const ${name}=${name === "api" || name === "createEventSource" ? `(...args)=>globalThis.__chatPresentationApi.${name}(...args)` : `globalThis.__chatPresentationApi.${name}`};`).join("\n"), shortCircuit: true };
      if (/\.(?:png|svg)(?:\?|$)/u.test(url)) return { format: "module", source: `export default ${JSON.stringify(url)};`, shortCircuit: true };
      return next(url, context);
    },
  });
  t.after(async () => { await dom.cleanup(); hook.deregister(); delete scope.__chatPresentationApi; });
  HTMLElement.prototype.scrollIntoView = () => {};
  HTMLElement.prototype.scrollTo = () => {};
  const { ChatPanel } = await import("../web-local/src/components/chat/ChatPanel.js");
  const render = (target: string | null, active = true, modelConfigurationRevision = 0, more: { onOpenModelSettings?: (page?: "providers") => void; onUploadDroppedFiles?: (transfer: DataTransfer) => Promise<string[]> } = {}) => dom.render(createElement(ChatPanel, { ...more, surfaceTabId: "chat-tab", active, modelConfigurationRevision, connectedFolder: { id: "folder", name: "Notes", connectedFolderRoot: "/folder" } as ConnectedFolderSummary,
    connectedFolderCustomizations: {}, targetConversationId: target, onAgentFinished() {} }));
  await render(targetConversationId);
  if (targetConversationId) await dom.waitFor(() => streams.has("/api/connected-folders/folder/conversations/chat/events"));
  const stream = streams.get("/api/connected-folders/folder/conversations/chat/events")!;
  const emit = async (value: Omit<ChatStreamEvent, "conversationId">) => { await dom.act(async () => { stream.onmessage?.({ data: JSON.stringify({ conversationId: "chat", ...value }) }); await Promise.resolve(); }); await dom.settle(); };
  return { dom, stream, streams, emit, render };
}

test("a failed Chat read can be retried in place", async t => {
  let ready = false;
  const { dom } = await chatHarness(t, async () => {
    if (!ready) throw new Error("Could not read this Chat.");
    return { messages: [userMessage] };
  });
  await dom.waitFor(() => !!dom.container.querySelector('[role="alert"]'));
  assert.match(dom.container.querySelector('[role="alert"]')!.textContent!, /Could not read this Chat/);
  const retry = [...dom.container.querySelectorAll("button")].find(button => button.textContent === "Try Again");
  ready = true;
  await dom.act(() => retry!.click());
  await dom.waitFor(() => dom.container.textContent!.includes("Update the notes"));
  assert.equal(dom.container.querySelector('[role="alert"]'), null);
});

test("selecting an unavailable Chat clears the previous reply and gives a way back", async t => {
  const { dom, render } = await chatHarness(t);
  await dom.waitFor(() => dom.container.textContent!.includes("Update the notes"));
  await render("removed-chat");
  await dom.waitFor(() => dom.container.textContent!.includes("This Chat is unavailable."));
  assert.match(dom.container.textContent!, /Choose another Chat in the sidebar/);
  assert.doesNotMatch(dom.container.textContent!, /Update the notes|Loading Chat/);
  assert.ok(dom.container.querySelector<HTMLButtonElement>('button[aria-label="Send Message"]')?.disabled);
  await render("chat");
  await dom.waitFor(() => dom.container.textContent!.includes("Update the notes"));
});

test("long Worker Chats open at the newest 50 messages and keep revealed history through a refresh", async t => {
  const messages = Array.from({ length: 120 }, (_, index) => ({ ...userMessage, id: String(index), content: `Saved message ${index}.` }));
  const pages: string[] = [];
  const { dom, streams, render } = await chatHarness(t, undefined, path => {
    const url = new URL(path, "http://local");
    if (url.searchParams.has("page")) {
      const cursor = url.searchParams.get("page")!;
      pages.push(cursor);
      const end = cursor === "latest" ? messages.length : Number(cursor);
      const first = Math.max(0, end - 50);
      return { messages: messages.slice(first, end).map((message, index) => ({ ...message, byteOffset: first + index, content: url.pathname.endsWith("/other") ? `Other ${message.content}` : message.content })),
        before: first || null, transcriptRevision: String(messages.length) };
    }
    if (path.endsWith("/conversations")) return { conversations: ["chat", "other"].map(id => ({ id, title: id, updatedAt: userMessage.createdAt })) };
  }, null);
  const list = dom.container.querySelector<HTMLElement>(".message-list")!;
  const resize = measureTranscript(t, list);
  const latest = () => [...dom.container.querySelectorAll("button")].find(button => button.textContent?.trim() === "Latest");
  const row = (id: number) => list.querySelector<HTMLElement>(`[data-chat-message="${id}"]`);
  const atBottom = () => list.scrollTop + list.clientHeight === list.scrollHeight;
  const scrollTo = (top: number) => dom.act(() => { list.scrollTop = top; list.dispatchEvent(new Event("scroll")); });

  await render("chat");
  await dom.waitFor(() => !!row(119));
  assert.ok(atBottom());
  assert.equal(latest(), undefined);
  assert.ok(pages.every(page => page === "latest"));
  assert.ok(list.querySelectorAll("article.message").length < 20);
  await dom.act(() => resize(row(119)!, 420)); // A picture acquired its natural height.
  assert.ok(atBottom());
  assert.equal(latest(), undefined);

  await scrollTo(17);
  const anchorTop = row(70)!.getBoundingClientRect().top;
  assert.ok(latest());
  await dom.act(() => [...list.querySelectorAll("button")].find(button => button.textContent === "Load Earlier Messages")!.click());
  await dom.waitFor(() => pages.includes("70") && !!row(69));
  assert.equal(row(70)!.getBoundingClientRect().top, anchorTop);
  await dom.act(() => resize(row(69)!, 240));
  assert.equal(row(70)!.getBoundingClientRect().top, anchorTop, "an earlier picture settling keeps the visible message in place");

  messages.push({ ...userMessage, id: "120", content: "Saved message 120." });
  const readsBeforeRefresh = pages.length;
  const stream = streams.get("/api/connected-folders/folder/conversations/chat/events")!;
  await dom.act(() => stream.onopen?.());
  await dom.waitFor(() => pages.length > readsBeforeRefresh);
  assert.equal(row(70)!.getBoundingClientRect().top, anchorTop);
  await scrollTo(0);
  assert.match(row(20)!.textContent!, /Saved message 20\./);
  await dom.act(() => latest()!.click());
  assert.ok(atBottom());
  assert.match(row(120)!.textContent!, /Saved message 120\./);
  assert.equal(latest(), undefined);

  await scrollTo(0);
  await dom.act(() => stream.onmessage?.({ data: JSON.stringify({ type: "turn_snapshot", conversationId: "chat",
    turnId: "current", running: true, text: "", presentation: { text: "", truncated: false,
      workTrail: [{ id: "sleep", kind: "tool", toolName: "bash", detail: "sleep 60", text: "Running", phase: "running" }] } }) }));
  assert.ok(latest(), "incoming work leaves the reader in history");
  await render("chat", false);
  assert.ok(row(120), "the background Chat keeps its newest saved message mounted");
  assert.ok(list.querySelectorAll("[data-chat-message]").length < 20, "the background Chat mounts only a slice of its history");
  await render("chat");
  assert.ok(atBottom(), "returning to the running Chat shows the current step");
  assert.ok(row(120));
  assert.ok(list.querySelector('button[aria-label="Running sleep 60"]'));
  assert.equal(latest(), undefined);
  await scrollTo(0);
  await render("other");
  await dom.waitFor(() => !!row(120)?.textContent?.includes("Other Saved message 120."));
  assert.ok(atBottom(), "switching Chats opens the other Chat at its end");
  assert.equal(latest(), undefined);
});

test("reactivating an idle Chat reads a background compaction notice saved while its stream was closed", async t => {
  let messages: ChatMessage[] = [userMessage];
  const { dom, stream, streams, render } = await chatHarness(t, async () => ({ messages }));
  await dom.waitFor(() => dom.container.textContent!.includes(userMessage.content));
  await render("chat", false);
  const notice: ChatMessage = { id: "background-compaction", role: "system", kind: "context_compaction", content: "Background context compacted.", createdAt: "2026-09-27T12:01:00Z" };
  messages = [userMessage, notice];
  await render("chat", true);
  const reopened = streams.get("/api/connected-folders/folder/conversations/chat/events")!;
  assert.notEqual(reopened, stream);
  await dom.act(() => reopened.onopen?.());
  await dom.waitFor(() => !!dom.container.querySelector('[role="note"]'));
  assert.match(dom.container.textContent!, /Background context compacted/);
  assert.equal(dom.container.querySelectorAll('[role="note"]').length, 1);
});

test("switching Chats cannot carry a previous Chat's compaction notices into the selected transcript", async t => {
  const notice: ChatMessage = { id: "compacted-a", role: "system", kind: "context_compaction", content: "Chat A was compacted.", createdAt: "2026-09-27T12:01:00Z" };
  const { dom, emit, render } = await chatHarness(t, async () => ({ messages: [userMessage, notice] }), path => {
    if (path === "/api/connected-folders/folder/conversations") return { conversations: [
      { id: "chat", title: "Notes", updatedAt: "2026-09-27T12:00:00Z" }, { id: "other", title: "Other", updatedAt: "2026-09-27T11:00:00Z" },
    ] };
    if (path.split("?")[0].endsWith("/conversations/other")) return { messages: [{ ...userMessage, id: "other-request", content: "Chat B request" }] };
  });
  await dom.waitFor(() => !!dom.container.querySelector('[role="note"]'));
  await emit({ type: "context_compacted", chatMessage: notice });
  await render("other");
  await dom.waitFor(() => dom.container.textContent!.includes("Chat B request"));
  assert.doesNotMatch(dom.container.textContent!, /Chat A was compacted/);
  assert.equal(dom.container.querySelector('[role="note"]'), null);
});

test("context usage updates during a turn and late runtime reads cannot restore old usage", async (t) => {
  const reads: Array<(value: unknown) => void> = [];
  const { dom, emit, stream } = await chatHarness(t, undefined, path => {
    if (path.endsWith("/runtime")) return new Promise(resolve => reads.push(resolve));
  });
  await emit({ type: "turn_state", running: true, turnId: "live" });
  await emit({ type: "runtime", runtime: { ...runtime, isStreaming: true, usage: { ...runtime.usage, contextTokens: 9000, contextPercent: 90 } } });
  const meter = () => dom.container.querySelector<HTMLElement>(".conversation-context-meter")!;
  assert.match(meter().title, /90% used · 9k of 10k tokens/);
  assert.ok(meter().classList.contains("warning"));
  assert.equal(meter().querySelector(".value")!.getAttribute("stroke-dasharray"), "90 100");
  await dom.act(async () => { reads.splice(0).forEach(resolve => resolve({ runtime })); });
  assert.match(meter().title, /90% used/);
  await emit({ type: "runtime", runtime: { ...runtime, isCompacting: true } });
  assert.match(meter().title, /Compacting conversation context/);
  await emit({ type: "runtime", runtime: { ...runtime, usage: { ...runtime.usage, contextTokens: null, contextPercent: null } } });
  assert.equal(meter().querySelector(".value"), null, "old pressure clears after compaction");
  assert.match(meter().title, /updates after the next reply/);
  // Reconnect without a new turn must refresh context too.
  await dom.act(() => stream.onopen?.());
  await dom.act(async () => { reads.splice(0).forEach(resolve => resolve({ runtime })); });
  assert.match(meter().title, /1k of 10k tokens/);
});

test("the context ring opens its own popover, and Compact Chat compacts this Chat", async (t) => {
  const full = { ...runtime, usage: { ...runtime.usage, contextTokens: 9000, contextPercent: 90, totalTokens: 42000 } };
  const compacts: Array<string | undefined> = [];
  const compacting = Promise.withResolvers<{ compacted: boolean }>();
  const { dom, emit } = await chatHarness(t, undefined, (path, options) => {
    if (path.endsWith("/runtime")) return { runtime: full };
    if (path.endsWith("/conversations/chat/compact")) { compacts.push(options.method); return compacting.promise; }
  });
  await emit({ type: "runtime", runtime: full });
  const meter = dom.container.querySelector<HTMLButtonElement>(".conversation-context-meter")!;
  assert.equal(meter.closest(".composer-model-control"), null, "the ring is not part of the model chip");
  assert.doesNotMatch(dom.container.querySelector<HTMLElement>(".composer-model-chip")!.title, /context/i);
  await dom.act(() => meter.click());
  const popover = dom.container.querySelector<HTMLElement>(".composer-context-menu")!;
  assert.match(popover.textContent!, /90%9k of 10k tokens/);
  assert.match(popover.textContent!, /42k tokens processed in this Chat/);
  assert.equal(dom.container.querySelector(".composer-model-menu"), null, "the model menu stays closed");
  const compact = [...popover.querySelectorAll("button")].find(button => button.textContent === "Compact Chat")!;
  await dom.act(async () => { compact.click(); await Promise.resolve(); });
  await dom.waitFor(() => compacts.length > 0);
  assert.deepEqual(compacts, ["POST"]);
  assert.equal(meter.getAttribute("aria-label"), "Context. Compacting conversation context");
  assert.equal(dom.container.querySelector('[aria-label="Stop Worker"]'), null);
  assert.doesNotMatch(dom.container.querySelector(".turn-announcer")!.textContent!, /working/i);
  await dom.act(() => compacting.resolve({ compacted: true }));
  await dom.waitFor(() => meter.textContent!.includes("Context"));
  assert.doesNotMatch(dom.container.querySelector(".turn-announcer")!.textContent!, /replied/i);
});

test("compaction notices appear once, survive delayed transcript reads, and reopen from storage", async (t) => {
  let release!: (value: { messages: ChatMessage[] }) => void;
  let held = false;
  const notice: ChatMessage = { id: "compacted", role: "system", kind: "context_compaction", content: "Conversation context compacted.", createdAt: "2026-09-27T12:01:00Z" };
  let messages = [userMessage, notice];
  const { dom, emit, stream } = await chatHarness(t, async () => held ? new Promise(resolve => { release = resolve; }) : { messages });
  await dom.waitFor(() => !!dom.container.querySelector('[role="note"]'));
  held = true;
  await dom.act(() => { stream.onopen?.(); stream.onopen?.(); });
  await dom.waitFor(() => !!release);
  await emit({ type: "context_compacted", chatMessage: notice });
  await emit({ type: "context_compacted", chatMessage: notice });
  await dom.act(async () => release({ messages: [userMessage] }));
  assert.equal(dom.container.querySelectorAll('[role="note"]').length, 1);
  assert.match(dom.container.textContent!, /Conversation context compacted/);
});

test("a typed /compact uses the Chat's compaction route, not a turn", async (t) => {
  const calls: Array<{ path: string; method?: string; body?: unknown }> = [];
  const { dom } = await chatHarness(t, undefined, (path, options) => {
    if (path.endsWith("/compact") || path.endsWith("/messages")) calls.push({ path, method: options.method, body: options.body });
    if (path.endsWith("/conversations/chat/compact")) return { compacted: true };
  });
  const composer = dom.container.querySelector<HTMLTextAreaElement>(".composer textarea")!;
  await dom.act(() => {
    Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, "value")!.set!.call(composer, "/compact keep the open questions");
    composer.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  await dom.act(async () => { dom.container.querySelector<HTMLButtonElement>('[aria-label="Send Message"]')!.click(); await Promise.resolve(); });
  await dom.waitFor(() => calls.length > 0 && !dom.container.querySelector('[aria-label="Stop Worker"]'));
  assert.deepEqual(calls, [{ path: "/api/connected-folders/folder/conversations/chat/compact", method: "POST", body: { customInstructions: "keep the open questions" } }]);
  assert.equal(composer.value, "", "the command leaves the composer");
});

test("a typed /compact in a new Chat does not create a conversation or send a model message", async (t) => {
  const writes: string[] = [];
  const { dom } = await chatHarness(t, undefined, (path, options) => {
    if (options.method === "POST") writes.push(path);
  }, null);
  const composer = dom.container.querySelector<HTMLTextAreaElement>(".composer textarea")!;
  await dom.act(() => {
    Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, "value")!.set!.call(composer, "/compact");
    composer.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  await dom.act(async () => { dom.container.querySelector<HTMLButtonElement>('[aria-label="Send Message"]')!.click(); });
  assert.deepEqual(writes, [], "a local command with nothing to compact must never start a paid turn");
  assert.equal(composer.value, "");
});

test("composer menus choose the available side and follow window resizing", async (t) => {
  const { dom, emit } = await chatHarness(t, undefined, (path) => {
    if (path.endsWith("/runtime")) return { runtime };
    if (path.startsWith("/api/agent/models")) return { models: [], status: { ready: true, configured: true } };
  });
  await emit({ type: "runtime", runtime });
  const elementPrototype = HTMLElement.prototype;
  const original = elementPrototype.getBoundingClientRect;
  let anchorTop = 390;
  HTMLElement.prototype.getBoundingClientRect = function () {
    if (this.matches(".chat-panel")) return new window.DOMRect(0, 80, 800, 720);
    if (this.matches(".composer-model-control")) return new window.DOMRect(24, anchorTop, 28, 30);
    return original.call(this);
  };
  t.after(() => { elementPrototype.getBoundingClientRect = original; });
  await dom.act(() => dom.container.querySelector<HTMLButtonElement>(".composer-model-chip")!.click());
  const control = dom.container.querySelector<HTMLElement>(".composer-model-control")!;
  assert.equal(control.dataset.menuPlacement, "below", "the centered composer has more room below");
  assert.equal(control.style.getPropertyValue("--composer-menu-available-height"), "371px");
  assert.equal(control.style.getPropertyValue("--composer-menu-room-rightward"), "768px", "a menu opening rightward stops short of the Chat's right edge");
  assert.equal(control.style.getPropertyValue("--composer-menu-room-leftward"), "44px", "a menu opening leftward stops short of the Chat's left edge");
  anchorTop = 740;
  await dom.act(() => { window.dispatchEvent(new Event("resize")); });
  assert.equal(control.dataset.menuPlacement, "above", "a composer at the bottom opens upward");
  assert.equal(control.style.getPropertyValue("--composer-menu-available-height"), "651px");
});

test("reasoning levels are one Tab stop that arrow keys move through without choosing", async (t) => {
  const levels: ConversationRuntime = { ...runtime, thinkingLevel: "low", thinkingLevels: ["off", "low", "high"] };
  const writes: string[] = [];
  const { dom, emit, render } = await chatHarness(t, undefined, (path, options) => {
    if (path.endsWith("/runtime")) return { runtime: levels };
    if (path.startsWith("/api/agent/models")) return { models: [], status: { ready: true, configured: true } };
    if (options.method === "POST") { writes.push(path); return {}; }
  });
  await render("chat", true, 0, { onOpenModelSettings: () => {} });
  await emit({ type: "runtime", runtime: levels });
  await dom.act(() => dom.container.querySelector<HTMLButtonElement>(".composer-model-chip")!.click());
  const radios = [...dom.container.querySelectorAll<HTMLButtonElement>('.composer-reasoning-levels [role="radio"]')];
  assert.deepEqual(radios.map((radio) => radio.tabIndex), [-1, 0, -1], "only the chosen level is a Tab stop");
  const focused = () => dom.container.ownerDocument.activeElement;
  const press = (key: string) => dom.act(() => { focused()!.dispatchEvent(new window.KeyboardEvent("keydown", { key, bubbles: true })); });
  const tabStops = () => radios.map((radio) => radio.tabIndex);
  await dom.act(() => radios[1]!.focus());
  await press("ArrowRight");
  assert.equal(focused(), radios[2]);
  await press("ArrowRight");
  assert.equal(focused(), radios[0], "moving past the last level wraps to the first");
  assert.deepEqual(tabStops(), [0, -1, -1], "the Tab stop follows focus, so Tab leaves the group from any level");
  await press("End");
  assert.equal(focused(), radios[2]);
  await press("ArrowLeft");
  assert.equal(focused(), radios[1]);
  assert.ok(dom.container.querySelector(".composer-model-menu"), "moving does not close the menu");
  assert.deepEqual(writes, [], "moving does not choose a level");
  await press("End");
  await dom.act(() => dom.container.querySelector<HTMLButtonElement>(".composer-model-settings")!.focus());
  assert.deepEqual(tabStops(), [-1, 0, -1], "leaving the group returns the Tab stop to the chosen level");
});

test("Chat reconnect replaces stable steps, resumes their updates, and clears a different turn", async (t) => {
  const { dom, emit } = await chatHarness(t);
  const snapshot: Omit<ChatStreamEvent, "conversationId"> = { type: "turn_snapshot", running: true, turnId: "turn-one", text: "Checking.", presentation: {
    text: "Checking.", assistantPresentation: { version: 1, truncated: false, segments: [{ start: 0, end: 9, kind: "progress", order: 1 }] }, truncated: false,
    workTrail: [{ id: "thinking:1", kind: "thinking", text: "", phase: "streaming", order: 0, startedAt: Date.now() - 5000 },
      { id: "tool:read", kind: "tool", toolName: "read", text: "Reading", detail: "notes.txt", phase: "running", order: 2 }],
  } };
  await emit(snapshot);
  await emit(snapshot);
  assert.equal(dom.container.querySelectorAll(".work-step").length, 3, "repeated snapshots replace rows rather than append");
  assert.match(dom.container.querySelector(".work-step-timer")!.textContent!, /[5-9]s/);
  assert.ok(dom.container.querySelector(".work-steps.running.open"), "progress does not fold the strip");
  await emit({ type: "tool", turnId: "turn-one", workTrailId: "tool:read", order: 2, toolName: "read", message: "Read", detail: "notes.txt", phase: "complete" });
  assert.equal(dom.container.querySelectorAll(".work-step.tool").length, 1);
  assert.ok(dom.container.querySelector(".work-step.tool.complete"));
  await emit({ type: "assistant_delta", turnId: "turn-one", order: 3, text: "\n\nReady." });
  assert.ok(dom.container.querySelector(".work-steps.running.open"));
  await emit({ type: "assistant_message", turnId: "turn-one", text: "Checking.\n\nReady.", assistantPresentation: { version: 1, truncated: false,
    segments: [{ start: 0, end: 9, kind: "progress", order: 1 }, { start: 11, end: 17, kind: "final", order: 3 }] } });
  assert.equal(dom.container.querySelector(".streaming > .message-body")?.textContent, "Ready.");
  assert.ok(dom.container.querySelector(".work-steps.settled"));
  await emit({ type: "turn_snapshot", turnId: "turn-two", running: true, text: "", presentation: { text: "", workTrail: [], truncated: false } });
  assert.doesNotMatch(dom.container.textContent!, /Checking\.|Ready\.|notes\.txt/);
  await emit({ type: "tool", turnId: "turn-one", workTrailId: "tool:read", order: 2, toolName: "read", message: "STALE STEP", phase: "complete" });
  assert.doesNotMatch(dom.container.textContent!, /STALE STEP/);
});

function replySnapshot(turnId: string, text: string): Omit<ChatStreamEvent, "conversationId"> {
  return { type: "turn_snapshot", running: true, turnId, text, presentation: {
    text, assistantPresentation: { version: 1, truncated: false, segments: [{ start: 0, end: text.length, kind: "final", order: 2 }] },
    workTrail: [{ id: "tool:read", kind: "tool", toolName: "read", text: "Read", detail: "notes.txt", phase: "complete", order: 1 }],
    truncated: false,
  } };
}

function savedReply(text: string): ChatMessage {
  return { id: "saved-reply", role: "assistant", content: text, createdAt: "2026-09-27T12:00:01Z",
    workTrail: [{ kind: "tool", toolName: "read", text: "Read", detail: "notes.txt", phase: "complete", order: 1 }] };
}

test("a saved edit loads only when View Edit opens and reuses the captured excerpt", async t => {
  const query = "edit=200&step=0&digest=fixture";
  const message = savedReply("Finished.");
  message.workTrail = [{ kind: "tool", toolName: "edit", text: "Edited", phase: "complete", detail: "notes.txt",
    editDetail: { path: "notes.txt", query, firstChangedLine: 3 } }];
  const reads: string[] = [];
  const { dom } = await chatHarness(t, async () => ({ messages: [userMessage, message] }), path => {
    if (!path.includes("?edit=")) return;
    reads.push(path);
    return { edit: { path: "notes.txt", diff: "+A saved change", firstChangedLine: 3, truncated: false } };
  });
  await dom.waitFor(() => dom.container.textContent!.includes("View Edit at Line 3"));
  const toggle = dom.container.querySelector<HTMLElement>(".work-step-edit summary")!;
  assert.equal(toggle.textContent, "View Edit at Line 3");
  assert.deepEqual(reads, []);
  await dom.act(() => toggle.click());
  await dom.waitFor(() => !!dom.container.querySelector(".work-step-edit code")?.textContent?.includes("+A saved change"));
  await dom.act(() => toggle.click());
  await dom.waitFor(() => !dom.container.querySelector(".work-step-edit code"));
  await dom.act(() => toggle.click());
  await dom.waitFor(() => !!dom.container.querySelector(".work-step-edit code"));
  assert.deepEqual(reads, ["/api/connected-folders/folder/conversations/chat?" + query]);
});

test("a follow-up entered while a new Chat is being created stays with that Chat", async t => {
  const creation = Promise.withResolvers<unknown>();
  const { dom, streams, render } = await chatHarness(t, undefined, (path, options) => {
    if (path.endsWith("/conversations") && options.method === "POST") return creation.promise;
  }, null);
  const textarea = dom.container.querySelector("textarea")!;
  const type = (value: string) => dom.act(() => {
    textarea.focus();
    Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, "value")!.set!.call(textarea, value);
    textarea.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  await type("Start here");
  await dom.press("Enter");
  await type("Check the dates");
  await dom.press("Enter", { metaKey: true });
  await dom.waitFor(() => !!dom.container.querySelector(".queued-send-bubble"));
  await dom.act(async () => {
    creation.resolve({ conversation: { id: "chat", title: "Notes", updatedAt: userMessage.createdAt } });
    await render("chat");
  });
  await dom.waitFor(() => streams.has("/api/connected-folders/folder/conversations/chat/events"));
  assert.match(dom.container.querySelector(".queued-send-bubble")!.textContent!, /Check the dates/);
});

test("a refused first Send keeps the draft and the Engine recovery instructions in the Chat", async t => {
  const { ApiError } = await import("../web-local/src/lib/api.js");
  const recovery = "The AmpleFile Engine could not start. Quit and reopen AmpleFile, then send your message again. If it still fails, reinstall AmpleFile.";
  const creation = Promise.withResolvers<unknown>();
  const { dom, streams, render } = await chatHarness(t, async () => ({ messages: [] }), (path, options) => {
    if (path.endsWith("/conversations") && options.method === "POST") return creation.promise;
    if (path.endsWith("/messages")) throw new ApiError(503, recovery);
  }, null);
  const composer = dom.container.querySelector("textarea")!;
  const draft = "Update my notes";
  await dom.act(() => {
    composer.focus();
    Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, "value")!.set!.call(composer, draft);
    composer.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  await dom.press("Enter");
  await dom.act(async () => {
    creation.resolve({ conversation: { id: "chat", title: "New Chat", updatedAt: userMessage.createdAt } });
    await render("chat");
  });
  const stream = streams.get("/api/connected-folders/folder/conversations/chat/events")!;
  await dom.act(() => stream.onopen?.());
  await dom.settle();
  assert.ok(dom.container.querySelector('[role="alert"]')?.textContent?.includes(recovery));
  assert.equal(composer.value, draft);
  assert.equal(dom.container.querySelector("article.message"), null);
});

test("a Worker steer names the displayed turn and a late refusal stays in the composer", async (t) => {
  const { ApiError } = await import("../web-local/src/lib/api.js");
  const writes: Array<{ path: string; body: unknown }> = [];
  const steerResponse = Promise.withResolvers<unknown>();
  const { dom, emit } = await chatHarness(t, undefined, (path, options) => {
    if (options.method !== "POST" && options.method !== "PUT") return;
    writes.push({ path, body: options.body });
    return steerResponse.promise;
  });
  await emit({ type: "turn_state", running: true, turnId: "turn-one" });
  const viewport = dom.container.querySelector<HTMLElement>(".message-list")!;
  Object.defineProperties(viewport, { clientHeight: { value: 200 }, scrollHeight: { value: 1500 } });
  viewport.scrollTop = 100;
  await dom.act(() => viewport.dispatchEvent(new Event("scroll")));
  await emit({ type: "assistant_delta", conversationId: "chat", turnId: "turn-one", text: "Checking." });
  assert.equal(dom.container.querySelector(".streaming")?.textContent, "Checking.");
  assert.equal(viewport.scrollTop, 100);
  assert.ok([...dom.container.querySelectorAll("button")].some(button => button.textContent?.trim() === "Latest"));
  const composer = dom.container.querySelector<HTMLTextAreaElement>(".composer textarea")!;
  await dom.act(() => {
    composer.focus();
    Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, "value")!.set!.call(composer, "Use the second note.");
    composer.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  await dom.act(() => dom.container.querySelector<HTMLButtonElement>('button[aria-label="Steer Message"]')!.click());
  assert.ok(viewport.scrollTop + viewport.clientHeight >= viewport.scrollHeight);
  assert.equal(writes[0]?.path, "/api/connected-folders/folder/conversations/chat/messages");
  assert.partialDeepStrictEqual(writes[0]?.body, { content: "Use the second note.", delivery: "steer", turnId: "turn-one" });
  await dom.act(() => {
    Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, "value")!.set!.call(composer, "Check the date.");
    composer.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  await emit({ type: "turn_state", running: true, turnId: "turn-two" });
  await dom.act(() => steerResponse.reject(new ApiError(409, "That turn has ended. Send a new message to continue.", "turn_settled")));
  await dom.waitFor(() => composer.value === "Use the second note.\nCheck the date.");
  assert.equal(writes.length, 1);
  assert.equal(dom.container.querySelector(".queued-send-row"), null);
});

test("reopening the model menu reads the current catalog and Use Default state", async (t) => {
  let folderHasChoice = true;
  const { dom, emit } = await chatHarness(t, undefined, (path) => {
    if (path.endsWith("/runtime")) return { runtime };
    if (path.startsWith("/api/agent/models")) return {
      models: [{ ...runtime.model, name: folderHasChoice ? "Previous Catalog Model" : "Current Catalog Model", authConfigured: true }],
      status: { ready: true, configured: true, provider: runtime.model?.provider, model: runtime.model?.id },
      harnessOwnChoice: folderHasChoice,
    };
  });
  await emit({ type: "runtime", runtime });
  const trigger = () => dom.container.querySelector<HTMLButtonElement>(".composer-model-chip")!;
  const menuText = () => dom.container.querySelector(".composer-model-menu")?.textContent ?? "";
  await dom.act(() => trigger().click());
  await dom.waitFor(() => menuText().includes("Previous Catalog Model"));
  assert.match(menuText(), /Use Default/);
  await dom.act(() => trigger().click());
  folderHasChoice = false;
  await dom.act(() => trigger().click());
  await dom.waitFor(() => menuText().includes("Current Catalog Model"));
  assert.doesNotMatch(menuText(), /Previous Catalog Model|Use Default/);
});

test("a failed settlement read preserves the reply and steps, ends running state, and retries into the saved transcript", async (t) => {
  let read = async (): Promise<{ messages: ChatMessage[] }> => ({ messages: [userMessage] });
  const { dom, emit } = await chatHarness(t, () => read());
  await emit(replySnapshot("turn-one", "Ready."));
  let recoveryStarted = false;
  let resolveRecovery!: (result: { messages: ChatMessage[] }) => void;
  read = async () => {
    read = () => { recoveryStarted = true; return new Promise((resolve) => { resolveRecovery = resolve; }); };
    throw new Error("Failed to fetch");
  };
  await emit({ type: "done", turnId: "turn-one" });
  assert.equal(dom.container.querySelector(".streaming > .message-body")?.textContent, "Ready.");
  assert.equal(dom.container.querySelectorAll(".work-step.tool").length, 1, "live steps survive a failed read");
  assert.equal(dom.container.querySelector(".work-steps.running"), null);
  assert.equal(dom.container.querySelector('[aria-label="Stop Worker"]'), null, "a settled Worker is no longer running");
  assert.match(dom.container.textContent!, /still reconnecting/);
  await dom.waitFor(() => recoveryStarted);
  await dom.act(() => { resolveRecovery({ messages: [userMessage, savedReply("Ready.")] }); });
  await dom.waitFor(() => dom.container.querySelector(".streaming") === null);
  assert.equal([...dom.container.querySelectorAll(".message-body")].filter((item) => item.textContent === "Ready.").length, 1);
  assert.equal(dom.container.querySelectorAll(".work-step.tool").length, 1, "the saved trail replaces the live trail");
  assert.equal(dom.container.querySelector('[aria-label="Stop Worker"]'), null);
  assert.doesNotMatch(dom.container.textContent!, /still reconnecting/);
});

for (const recoveryOutcome of ["resolved", "rejected"] as const) {
  test(`a ${recoveryOutcome} settlement retry cannot change a newer running turn`, async (t) => {
    let read = async (): Promise<{ messages: ChatMessage[] }> => ({ messages: [userMessage] });
    const { dom, emit } = await chatHarness(t, () => read());
    await emit(replySnapshot("turn-one", "Old reply."));
    let recoveryStarted = false;
    let resolveRecovery!: (result: { messages: ChatMessage[] }) => void;
    let rejectRecovery!: (error: Error) => void;
    read = async () => {
      read = () => { recoveryStarted = true; return new Promise((resolve, reject) => { resolveRecovery = resolve; rejectRecovery = reject; }); };
      throw new Error("Failed to fetch");
    };
    await emit({ type: "done", turnId: "turn-one" });
    await dom.waitFor(() => recoveryStarted);
    read = async () => ({ messages: [userMessage, { ...userMessage, id: "new-request", content: "New request" }] });
    await emit(replySnapshot("turn-two", "New reply."));
    await dom.act(() => {
      if (recoveryOutcome === "resolved") resolveRecovery({ messages: [userMessage, savedReply("Old reply.")] });
      else rejectRecovery(new Error("Failed to fetch stale recovery"));
    });
    await dom.settle();
    assert.equal(dom.container.querySelector(".streaming > .message-body")?.textContent, "New reply.");
    assert.ok(dom.container.querySelector('[aria-label="Stop Worker"]'), "the newer turn remains running");
    assert.doesNotMatch(dom.container.textContent!, /Old reply\.|stale recovery|still reconnecting/);
  });
}

test("sending the next message fences a pending recovery before its turn snapshot arrives", async (t) => {
  let read = async (): Promise<{ messages: ChatMessage[] }> => ({ messages: [userMessage] });
  const { dom, stream, emit } = await chatHarness(t, () => read());
  await dom.act(() => { stream.onopen?.(); });
  await emit(replySnapshot("turn-one", "Old reply."));
  let recoveryStarted = false;
  let resolveRecovery!: (result: { messages: ChatMessage[] }) => void;
  read = async () => {
    read = () => { recoveryStarted = true; return new Promise((resolve) => { resolveRecovery = resolve; }); };
    throw new Error("Failed to fetch");
  };
  await emit({ type: "done", turnId: "turn-one" });
  await dom.waitFor(() => recoveryStarted);
  const composer = dom.container.querySelector<HTMLTextAreaElement>(".composer textarea")!;
  await dom.act(() => {
    Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, "value")!.set!.call(composer, "New request");
    composer.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  await dom.act(async () => {
    dom.container.querySelector<HTMLButtonElement>('[aria-label="Send Message"]')!.click();
    await Promise.resolve();
    await Promise.resolve();
  });
  await dom.waitFor(() => Boolean(dom.container.querySelector('[aria-label="Stop Worker"]')));
  await dom.act(() => { resolveRecovery({ messages: [userMessage, savedReply("Old reply.")] }); });
  await dom.settle();
  assert.ok(dom.container.querySelector('[aria-label="Stop Worker"]'));
  assert.match(dom.container.textContent!, /New request/);
  assert.doesNotMatch(dom.container.textContent!, /Old reply\.|still reconnecting/);
});

test("sending clears the last reply by the time the Worker shows as running", async (t) => {
  let read = async (): Promise<{ messages: ChatMessage[] }> => ({ messages: [userMessage] });
  const { dom, stream, emit } = await chatHarness(t, () => read());
  await dom.act(() => { stream.onopen?.(); });
  // A failed settlement read leaves the last reply on screen while the Worker is idle.
  await emit(replySnapshot("turn-one", "Old reply."));
  read = async () => {
    read = async () => ({ messages: [userMessage] });
    throw new Error("Failed to fetch");
  };
  await emit({ type: "done", turnId: "turn-one" });
  assert.equal(dom.container.querySelector(".streaming > .message-body")?.textContent, "Old reply.");
  assert.equal(dom.container.querySelectorAll('[aria-label="Stop Worker"]').length, 0);

  const composer = dom.container.querySelector<HTMLTextAreaElement>(".composer textarea")!;
  await dom.act(() => {
    Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, "value")!.set!.call(composer, "New request");
    composer.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  await dom.act(() => { dom.container.querySelector<HTMLButtonElement>('[aria-label="Send Message"]')!.click(); });
  assert.equal(dom.container.querySelectorAll('[aria-label="Stop Worker"]').length, 1, "the Worker shows as running at once");
  assert.equal(dom.container.querySelectorAll(".streaming > .message-body").length, 0, "and the last reply is already gone");
  assert.doesNotMatch(dom.container.textContent!, /Old reply\./);
});

test("a turn that ends without its done frame keeps the hidden reasoning's real duration", async (t) => {
  let messages: ChatMessage[] = [userMessage];
  const { dom, emit } = await chatHarness(t, async () => ({ messages }));
  await dom.waitFor(() => dom.container.textContent!.includes(userMessage.content));
  await emit({ type: "turn_state", running: true, turnId: "turn-one" });
  await emit({ type: "assistant_thinking", turnId: "turn-one", thinkingPhase: "start", workTrailId: "thinking:1", startedAt: Date.now() - 30_000, order: 0 });
  // A reconnect missed `done`; the saved reply has no trail of its own, so the live steps stay.
  messages = [userMessage, { id: "reply", role: "assistant", content: "Done.", createdAt: "2026-09-27T12:00:05Z" }];
  await emit({ type: "turn_state", running: false, turnId: "turn-one" });
  await dom.waitFor(() => dom.container.querySelectorAll('[aria-label="Stop Worker"]').length === 0 && /Done\./.test(dom.container.textContent!));
  const thought = [...dom.container.querySelectorAll(".work-step.thinking")].map((row) => row.textContent);
  assert.equal(thought.length, 1);
  assert.match(thought[0]!, /^Thought for 3[0-2]s$/);
});

test("a closed Worker model picker does no catalog work during drafting and composition cannot choose a model", async t => {
  let catalogReads = 0;
  let saves = 0;
  const models = Array.from({ length: 80 }, (_, i) => ({
    provider: "fixture", id: "opt-" + i, name: "Choice " + i, get authConfigured() { catalogReads++; return true; },
  }));
  const { dom, render } = await chatHarness(t, undefined, (path, options) => {
    if (path.endsWith("/runtime")) return { runtime };
    if (path.includes("/agent/models?")) return { models, status: { configured: true, provider: "fixture", model: "chat" } };
    if (path === "/api/agent/model-defaults" && options.method === "PUT") { saves++; return {}; }
    return undefined;
  });
  await render("chat", true, 8);
  const trigger = () => dom.container.querySelector<HTMLButtonElement>('[aria-label^="Change the model saved"]')!;
  await dom.waitFor(() => !!trigger());
  await dom.act(() => trigger().click());
  const filter = () => dom.container.querySelector<HTMLInputElement>(".composer-model-filter")!;
  await dom.waitFor(() => !!filter());
  assert.ok(catalogReads >= models.length);
  const options = () => [...dom.container.querySelectorAll<HTMLButtonElement>('[role="option"]')];
  assert.equal(options().filter(button => button.tabIndex === 0).length, 1);
  await dom.act(() => filter().focus());
  await dom.press("ArrowDown");
  await dom.press("ArrowDown");
  assert.equal(document.activeElement, options()[1]);
  assert.deepEqual(options().filter(button => button.tabIndex === 0), [options()[1]]);
  assert.equal(saves, 0);
  await dom.act(() => {
    filter().focus();
    Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value")!.set!.call(filter(), "Choice 5");
    filter().dispatchEvent(new Event("input", { bubbles: true }));
  });
  await dom.press("Enter", { isComposing: true });
  assert.equal(saves, 0, "accepting composed text leaves the model choice alone");
  assert.ok(filter());
  await dom.press("Enter");
  assert.equal(saves, 1);
  await dom.waitFor(() => !filter());
  const before = catalogReads;
  const box = dom.container.querySelector<HTMLTextAreaElement>('[aria-label="Message Worker"]')!;
  for (const draft of ["h", "he", "hel", "hello"]) await dom.act(() => {
    Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, "value")!.set!.call(box, draft);
    box.dispatchEvent(new Event("input", { bubbles: true }));
  });
  assert.equal(catalogReads - before, 0, "a closed picker must not scan every model on draft edits");
});

test("a catalog refresh removes the previous model choices while the new provider list is pending", async t => {
  const item = (name: string) => ({ provider: "fixture", id: name, name, authConfigured: true });
  const list = (name: string) => ({ models: [item(name)], status: { configured: true, provider: "fixture", model: name } });
  let defer = false;
  let finish: (() => void) | undefined;
  const { dom, render } = await chatHarness(t, undefined, path => {
    if (path.endsWith("/runtime")) return { runtime };
    if (path.startsWith("/api/agent/models?")) return defer ? new Promise(resolve => { finish = () => resolve(list("New choice")); }) : list("Previous choice");
  });
  await render("chat", true, 21);
  const trigger = () => dom.container.querySelector<HTMLButtonElement>(".composer-model-chip")!;
  await dom.waitFor(() => !!trigger());
  await dom.act(() => trigger().click());
  const options = () => [...dom.container.querySelectorAll<HTMLElement>(".composer-model-options [role=option]")].map(option => option.textContent);
  await dom.waitFor(() => options().includes("Previous choice"));
  defer = true;
  await render("chat", true, 22);
  await dom.waitFor(() => !!finish);
  assert.deepEqual(options(), [], "the old provider list cannot be chosen while it is being replaced");
  await dom.act(() => finish!());
  assert.deepEqual(options(), ["New choice"]);
});

test("on the engine the model picker names the default, offers Use Default to a Worker with its own model, and sends a provider that is not ready to AI Providers", async t => {
  const model = (provider: string, providerName: string, id: string, name: string) => ({ provider, providerName, id, name, group: providerName, authConfigured: true });
  const harness = (id: string, name: string, state: "ready" | "signed-out" | "missing") => ({
    id, name, installed: state !== "missing", ready: state === "ready", signedIn: state === "ready" ? true : state === "signed-out" ? false : null,
    version: null, message: null, setupUrl: "https://example.test", installCommand: "install", signInCommand: "sign-in", models: [],
  });
  const models = [model("claudeAgent", "Claude Code", "sonnet", "Sonnet"), model("claudeAgent", "Claude Code", "opus", "Opus"), model("codex", "Codex", "deep", "Deep")];
  let signedOut = false;
  const harnesses = () => [
    harness("claudeAgent", "Claude Code", signedOut ? "signed-out" : "ready"),
    harness("codex", "Codex", signedOut ? "signed-out" : "ready"),
    harness("antigravity", "Antigravity", "signed-out"),
    harness("pi", "Pi", "missing"),
  ].map((app) => ({ ...app, models: app.ready ? models.filter((model) => model.provider === app.id) : [] }));
  // The Worker starts with its own model, Codex's; the default is Claude Code's Sonnet.
  let own: { provider: string; model: string } | null = { provider: "codex", model: "deep" };
  const settings = () => ({ models: signedOut ? [] : models, harnesses: harnesses(), harnessOwnChoice: own !== null, status: { ready: !signedOut, configured: true, provider: own?.provider ?? "claudeAgent", model: own?.model ?? "sonnet" } });
  const writes: Array<{ path: string; body: unknown }> = [];
  const opened: unknown[] = [];
  const { dom, render } = await chatHarness(t, undefined, (path, options) => {
    if (path.endsWith("/runtime")) return { runtime: { ...runtime, model: { provider: "codex", id: "deep", name: "Deep" } } };
    if (path.startsWith("/api/agent/models?")) return settings();
    if (options.method === "PUT" && path === "/api/agent/model-defaults") {
      writes.push({ path, body: options.body });
      own = (options.body as { choice: typeof own }).choice;
      return {};
    }
  });
  await render("chat", true, 1, { onOpenModelSettings: page => { opened.push(page); } });
  const trigger = () => dom.container.querySelector<HTMLButtonElement>(".composer-model-chip")!;
  await dom.waitFor(() => !!trigger());
  const open = async () => { await dom.act(() => trigger().click()); await dom.waitFor(() => !!dom.container.querySelector(".composer-model-options [role=option]")); };
  const options = () => [...dom.container.querySelectorAll<HTMLElement>(".composer-model-options [role=option]")].map(option => option.textContent);
  const headings = () => [...dom.container.querySelectorAll<HTMLElement>(".composer-model-options .composer-model-provider")].map(heading => heading.textContent);
  const option = (text: string) => [...dom.container.querySelectorAll<HTMLButtonElement>(".composer-model-options [role=option]")].find(item => item.textContent === text)!;

  await open();
  assert.deepEqual(headings(), ["Current", "Claude Code"]);
  assert.deepEqual(options(), ["Deep", "Use Default", "Sonnet", "Opus", "AntigravitySign In Needed", "PiNot Installed"]);

  // A provider that cannot run a Chat is a way to its setup, never a choice.
  await dom.act(() => option("AntigravitySign In Needed").click());
  assert.deepEqual([opened, writes], [["providers"], []]);
  assert.equal(dom.container.querySelector(".composer-model-menu"), null);

  await open();
  await dom.act(() => option("Use Default").click());
  await dom.waitFor(() => writes.length === 1);
  const target = { kind: "connected-folder", connectedFolderId: "folder" };
  assert.deepEqual(writes, [{ path: "/api/agent/model-defaults", body: { target, choice: null } }]);

  // Following the default: the current model is headed Default, and there is nothing to give up.
  await open();
  assert.deepEqual(headings(), ["Default", "Claude Code", "Codex"]);
  assert.deepEqual(options(), ["Sonnet", "Opus", "Deep", "AntigravitySign In Needed", "PiNot Installed"]);

  // Selecting the inherited model pins it as this Worker's own.
  await dom.act(() => option("Sonnet").click());
  await dom.waitFor(() => writes.length === 2);
  assert.deepEqual(writes[1], { path: "/api/agent/model-defaults", body: { target, choice: { provider: "claudeAgent", model: "sonnet" } } });
  await open();
  assert.ok(options().includes("Use Default"));

  // When all apps sign out, both recovery paths are still available.
  signedOut = true;
  await render("chat", true, 2, { onOpenModelSettings: page => { opened.push(page); } });
  await dom.waitFor(() => Boolean(option("Claude CodeSign In Needed")));
  assert.equal(dom.container.querySelector(".composer-command-menu-heading")?.textContent, "Model for Next Message");
  assert.ok(option("Use Default"));
  await dom.act(() => option("Claude CodeSign In Needed").click());
  assert.deepEqual(opened, ["providers", "providers"]);
  await open();
  await dom.act(() => option("Use Default").click());
  await dom.waitFor(() => own === null);
});

test("when another window changes the queue, a stale edit keeps the new words and a stale Cancel takes nothing back", async t => {
  const { ChatQueueConflict } = await import("../web-local/src/lib/api.js");
  const changes: Array<{ method?: string; body?: unknown }> = [];
  const { dom, emit } = await chatHarness(t, undefined, (path, options) => {
    if (!path.endsWith("/queue")) return;
    changes.push(options);
    throw new ChatQueueConflict("Review the current draft.", { revision: changes.length + 7, queued: { content: "Newest draft " + changes.length } });
  });
  await emit({ type: "turn_state", running: true, turnId: "running" });
  await emit({ type: "queued_message", revision: 7, queued: { content: "First draft", updatedAt: userMessage.createdAt } });
  const textarea = dom.container.querySelector("textarea")!;
  await dom.act(() => {
    textarea.focus();
    Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, "value")!.set!.call(textarea, "My addition");
    textarea.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  await dom.act(() => dom.container.querySelector<HTMLButtonElement>('button[aria-label="Queue Message"]')!.click());
  await dom.waitFor(() => textarea.value === "My addition");
  assert.partialDeepStrictEqual(changes[0], { method: "PUT", body: { expectedRevision: 7, content: "First draft\nMy addition" } });
  assert.match(dom.container.querySelector(".queued-send-bubble")!.textContent!, /Newest draft 1/);
  await dom.act(() => dom.container.querySelector<HTMLButtonElement>('[aria-label="Edit Queued Message"]')!.click());
  await dom.waitFor(() => !!dom.container.querySelector(".queued-send-bubble")?.textContent?.includes("Newest draft 2"));
  assert.deepEqual(changes[1], { method: "DELETE", body: { expectedRevision: 8 } });
  assert.equal(textarea.value, "My addition");
});

for (const edit of ["Up Arrow", "Edit Queued Message"]) test(`${edit} returns the queued words to the focused Worker composer`, async t => {
  const content = "Review the remaining notes.";
  const { dom, emit } = await chatHarness(t, undefined, (path, options) => {
    if (path.endsWith("/queue") && options.method === "DELETE") return { revision: 2, queued: { content } };
  });
  await emit({ type: "turn_state", running: true, turnId: "current" });
  await emit({ type: "queued_message", revision: 1, queued: { content, updatedAt: userMessage.createdAt } });
  assert.ok(dom.container.textContent!.includes(`Queued${content}`));
  const composer = dom.container.querySelector<HTMLTextAreaElement>('[aria-label="Message Worker"]')!;
  await dom.act(() => {
    if (edit === "Up Arrow") {
      composer.focus();
      composer.dispatchEvent(new window.KeyboardEvent("keydown", { key: "ArrowUp", bubbles: true }));
    } else dom.container.querySelector<HTMLButtonElement>('[aria-label="Edit Queued Message"]')!.click();
  });
  await dom.waitFor(() => composer.value === content && document.activeElement === composer);
  assert.equal(dom.container.querySelector('[aria-label="Edit Queued Message"]'), null);
});

test("a file dropped into one Worker Chat cannot attach to the next Chat shown", async t => {
  const upload = Promise.withResolvers<string[]>();
  let started = false;
  const admissions: unknown[] = [];
  const { dom, render } = await chatHarness(t, undefined, (path, options) => {
    if (path === "/api/connected-folders/folder/conversations") return { conversations: [
      { id: "chat", title: "Notes" }, { id: "other", title: "Invoices" },
    ] };
    if (path.split("?")[0].endsWith("/conversations/other")) return { messages: [{ ...userMessage, content: "Review the invoices" }] };
    if (path.endsWith("/context-attachments")) {
      admissions.push(options.body);
      return { attachment: { sourcePath: "Dropped/notes.png", sourceFileName: "notes.png" } };
    }
  });
  const handles = { onUploadDroppedFiles: () => { started = true; return upload.promise; } };
  await render("chat", true, 0, handles);
  const drop = new window.Event("drop", { bubbles: true, cancelable: true });
  Object.defineProperty(drop, "dataTransfer", { value: { types: ["Files"] } });
  await dom.act(() => { dom.container.querySelector('[aria-label="Message Worker"]')!.dispatchEvent(drop); });
  assert.ok(started);
  await render("other", true, 0, handles);
  await dom.waitFor(() => dom.container.textContent!.includes("Review the invoices"));
  await dom.act(() => upload.resolve(["Dropped/notes.png"]));
  assert.deepEqual(admissions, []);
  assert.doesNotMatch(dom.container.textContent!, /notes.png|Attaching/);
});
