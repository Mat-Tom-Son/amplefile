import { logicalEventController } from "./support/local-events.js";
import assert from "node:assert/strict";
import { createElement, useState } from "react";
import { createRequire, registerHooks } from "node:module";
import test from "node:test";
import { useBootstrapRefresh } from "../web-local/src/hooks/useBootstrapRefresh.js";
import { useModelConfigurationRevision } from "../web-local/src/hooks/useModelConfigurationRevision.js";
import { firstListingWaitMs, useFolderListing } from "../web-local/src/components/file-manager/useFolderListing.js";
import type { ConnectedFolderSummary } from "../web-local/src/types.js";
import { createDomHarness } from "./support/dom.js";

const connectedFolder = (id: string) => ({ id, name: id, connectedFolderRoot: `/tmp/${id}`, location: { storage: "linked" } }) as ConnectedFolderSummary;
const closedStream = (init?: RequestInit) => new Response(new ReadableStream({ start(controller) { init?.signal?.addEventListener("abort", () => controller.close(), { once: true }); } }), { headers: { "content-type": "text/event-stream" } });

test("newer registry reads win and a removed surface cannot report a late read failure", async (t) => {
  const dom = await createDomHarness(); t.after(() => dom.cleanup());
  const previousFetch = globalThis.fetch; t.after(() => { globalThis.fetch = previousFetch; });
  const pending: Array<(response: Response) => void> = [];
  globalThis.fetch = (() => new Promise<Response>((resolve) => pending.push(resolve))) as typeof fetch;
  const failures: string[] = [];
  function Registry() {
    const [ids, setIds] = useState<string[]>([]);
    const refresh = useBootstrapRefresh(true, (value) => setIds(value.connectedFolders.map((item) => item.id)), (error) => failures.push(error));
    return createElement("button", { onClick: () => void refresh() }, ids.join(",") || "Refresh");
  }
  await dom.render(createElement(Registry));
  await dom.act(() => dom.container.querySelector("button")!.click());
  await dom.act(() => dom.container.querySelector("button")!.click());
  await dom.act(() => pending[1]!(Response.json({ connectedFolders: [connectedFolder("survivor")] })));
  await dom.act(() => pending[0]!(Response.json({ connectedFolders: [connectedFolder("deleted"), connectedFolder("survivor")] })));
  assert.equal(dom.container.textContent, "survivor");
  await dom.act(() => dom.container.querySelector("button")!.click());
  await dom.render(null);
  await dom.act(() => pending[2]!(Response.json({ error: "Connected Folder not found" }, { status: 404 })));
  assert.deepEqual(failures, []);
});

test("an external agent hint refreshes draft models while existing Chat sessions keep their model", async (t) => {
  const { ChatPanel } = await loadChatPanel(t);
  const dom = await createDomHarness(); t.after(() => dom.cleanup());
  HTMLElement.prototype.scrollIntoView = () => {}; // jsdom has no layout/scroll implementation.
  const previousFetch = globalThis.fetch; t.after(() => { globalThis.fetch = previousFetch; });
  let stream!: ReadableStreamDefaultController<Uint8Array>;
  let model = { provider: "openrouter", id: "z-ai/glm", name: "Old GLM" };
  const nextModel = { provider: "openrouter", id: "deepseek/deepseek-v4.1-flash", name: "DeepSeek Flash" };
  let configured: unknown;
  globalThis.fetch = (async (input, init) => {
    const path = String(input);
    if (path.endsWith("/api/events")) return new Response(new ReadableStream({ start(controller) { stream = logicalEventController(controller, init); init?.signal?.addEventListener("abort", () => controller.close(), { once: true }); } }), { headers: { "content-type": "text/event-stream" } });
    if (path.includes("/agent/composer")) return Response.json({ composer: { model, thinkingLevel: "off", thinkingLevels: ["off"] } });
    if (path.includes("/agent/status")) return Response.json({ status: { configured: true, provider: model.provider, model: model.id } });
    if (path.includes("/agent/models")) return Response.json({ models: [model, nextModel].map((item) => ({ ...item, authConfigured: true })), status: { configured: true, provider: model.provider, model: model.id } });
    if (path.endsWith("/agent/configure")) {
      configured = JSON.parse(String(init?.body));
      model = nextModel;
      return Response.json({ status: { configured: true, provider: model.provider, model: model.id } });
    }
    if (path.endsWith("/agent/catalog")) return Response.json({ commands: [], skills: [], extensions: [], diagnostics: [] });
    if (path.endsWith("/conversations")) return Response.json({ conversations: [{ id: "saved", title: "Existing work", createdAt: "2026-09-12T12:00:00.000Z", updatedAt: "2026-09-12T12:00:00.000Z" }] });
    if (path.endsWith("/saved")) return Response.json({ messages: [{ id: "message", role: "assistant", content: "Saved response", createdAt: "2026-09-12T12:00:00.000Z" }] });
    if (path.endsWith("/saved/runtime")) return Response.json({ runtime: {
      sessionId: "saved", model: { provider: "openrouter", id: "old/session", name: "Session Model" },
      usage: { contextTokens: 42, contextWindow: 4096, contextPercent: 1, totalTokens: 42, cost: 0 },
      thinkingLevel: "off", thinkingLevels: ["off"], activeTools: [], isStreaming: false, isCompacting: false,
    } });
    if (path.endsWith("/saved/work")) return Response.json({ work: null });
    if (path.endsWith("/saved/events")) return closedStream(init);
    throw new Error(`Unexpected request: ${path}`);
  }) as typeof fetch;
  function Chat() {
    const [revision] = useModelConfigurationRevision();
    const props = { connectedFolder: connectedFolder("workshop"), connectedFolderCustomizations: {}, modelConfigurationRevision: revision, contextPathRequest: null, selectedPath: null, onAgentFinished() {} };
    return createElement("div", null,
      createElement("section", { id: "draft" }, createElement(ChatPanel, { ...props, surfaceTabId: "draft" })),
      createElement("section", { id: "other-draft" }, createElement(ChatPanel, { ...props, surfaceTabId: "other-draft", active: false })),
      createElement("section", { id: "saved" }, createElement(ChatPanel, { ...props, surfaceTabId: "saved", targetConversationId: "saved", active: false })),
    );
  }
  await dom.render(createElement(Chat));
  await dom.waitFor(() => dom.container.textContent?.includes("Old GLM") === true);
  await dom.waitFor(() => dom.container.querySelector("#saved")?.textContent?.includes("Session Model") === true);
  const trigger = dom.container.querySelector<HTMLButtonElement>('#draft button[aria-label^="Change the model"]')!;
  await dom.act(() => trigger.focus());
  await dom.press("ArrowDown");
  await dom.waitFor(() => document.activeElement?.textContent === "Old GLM");
  await dom.press("ArrowDown");
  assert.equal(document.activeElement?.textContent, "DeepSeek Flash");
  await dom.press("Home");
  assert.equal(document.activeElement?.textContent, "Old GLM");
  await dom.press("End");
  assert.equal(document.activeElement?.textContent, "DeepSeek Flash");
  await dom.press("Escape");
  assert.equal(document.activeElement, trigger);
  assert.equal(dom.container.querySelector('[role="listbox"]'), null);
  await dom.press("ArrowUp");
  await dom.waitFor(() => document.activeElement?.textContent === "DeepSeek Flash");
  await dom.act(() => (document.activeElement as HTMLButtonElement).click());
  await dom.waitFor(() => trigger.textContent?.includes("DeepSeek Flash") === true);
  assert.equal(document.activeElement, trigger, "choosing a model keeps focus when its option unmounts");
  assert.deepEqual(configured, { scope: "connected-folder", connectedFolderId: "workshop", provider: nextModel.provider, model: nextModel.id });
  await dom.act(async () => { stream.enqueue(new TextEncoder().encode('data: {"type":"models"}\n\n')); await new Promise(setImmediate); });
  await dom.waitFor(() => dom.container.querySelector("#other-draft")?.textContent?.includes("DeepSeek Flash") === true);
  assert.doesNotMatch(dom.container.textContent ?? "", /Old GLM/);
  assert.match(dom.container.querySelector("#saved")?.textContent ?? "", /Session Model/);
});

async function loadChatPanel(t: { after: (cleanup: () => void) => void }) {
  // Vite supplies SVG URLs and CommonJS icon exports in the app. The DOM
  // test needs only inert graphics; the real Chat state/effects stay intact.
  const iconNames = Object.keys(createRequire(import.meta.url)("@fluentui/react-icons")).filter((name) => /^[A-Za-z_$][\w$]*$/.test(name));
  const assets = registerHooks({
    resolve(specifier, context, next) { return specifier === "@fluentui/react-icons" ? { url: "test:fluent-icons", shortCircuit: true } : next(specifier, context); },
    load(url, context, next) {
      if (url === "test:fluent-icons") return { format: "module", source: iconNames.map((name) => `export const ${name}=${name === "bundleIcon" ? "(filled)=>filled" : "()=>null"};`).join("\n"), shortCircuit: true };
      return /\.svg(?:\?|$)/.test(url) ? { format: "module", source: `export default ${JSON.stringify(url)};`, shortCircuit: true } : next(url, context);
    },
  });
  t.after(() => assets.deregister());
  return import("../web-local/src/components/chat/ChatPanel.js");
}

test("attached file references show only the file icon, name and removal control, and deduplicate paths", async (t) => {
  const { ChatPanel } = await loadChatPanel(t);
  const dom = await createDomHarness();
  HTMLElement.prototype.scrollIntoView = () => {};
  const previousFetch = globalThis.fetch;
  t.after(async () => { await dom.cleanup(); globalThis.fetch = previousFetch; });
  const target = connectedFolder("workshop");
  const path = "Notes/Review.pdf";
  let attachmentRequests = 0;
  globalThis.fetch = (async (input, init) => {
    const url = String(input);
    if (url === "/api/events") return closedStream(init);
    if (url.endsWith("/context-attachments")) {
      attachmentRequests++;
      return Response.json({ attachment: { sourcePath: path, sourceFileName: "Review.pdf", mode: "path_only_reference", includedInPrompt: false, reason: null, warnings: [] } });
    }
    if (url.endsWith("/conversations")) return Response.json({ conversations: [] });
    if (url.endsWith("/agent/catalog")) return Response.json({ commands: [], skills: [], extensions: [], diagnostics: [] });
    if (url.includes("/agent/status")) return Response.json({ status: { configured: true, provider: "test", model: "synthetic" } });
    if (url.includes("/agent/composer")) return Response.json({ composer: { thinkingLevel: "off", thinkingLevels: ["off"] } });
    throw new Error(`Unexpected request: ${url}`);
  }) as typeof fetch;
  const chatProps = {
    connectedFolder: target, connectedFolderCustomizations: {},
    selectedPath: null, onAgentFinished() {}, surfaceTabId: "attachment-chat",
  };
  const request = (id: number) => ({ id, paths: [path], connectedFolderId: target.id, surfaceTabId: "attachment-chat" });
  await dom.render(createElement(ChatPanel, { ...chatProps, contextPathRequest: request(1) }));
  await dom.waitFor(() => dom.container.querySelector(".context-chip-name")?.textContent === "Review.pdf");
  const chip = dom.container.querySelector<HTMLElement>(".context-chip")!;
  assert.equal(chip.className, "context-chip", "a normal reference has no error or extraction state styling");
  assert.equal(chip.title, path);
  assert.ok(chip.querySelector(".file-icon"));
  assert.equal(chip.querySelectorAll("button").length, 1, "the only chip action is removal");
  assert.equal(chip.querySelector(".context-chip-status"), null);
  await dom.render(createElement(ChatPanel, { ...chatProps, contextPathRequest: request(2) }));
  assert.equal(dom.container.querySelectorAll(".context-chip").length, 1);
  assert.equal(attachmentRequests, 1);
  await dom.act(() => { chip.querySelector<HTMLButtonElement>("button")!.click(); });
  assert.equal(dom.container.querySelector('[aria-label="Attached files"]'), null);
});

test("an externally accepted answer is visible during its continuation and an older settlement cannot restore the previous reply", async (t) => {
  const { ChatPanel } = await loadChatPanel(t);
  const dom = await createDomHarness();
  HTMLElement.prototype.scrollIntoView = () => {};
  const previousFetch = globalThis.fetch;
  t.after(async () => { await dom.cleanup(); globalThis.fetch = previousFetch; });
  const stamp = "2026-09-12T12:00:00Z";
  let messages = [{ id: "old", role: "assistant", content: "Previous reply", createdAt: stamp }];
  let send!: (event: Record<string, unknown>) => void;
  let lastSubscriptions: Array<{ path: string }> = [];
  let holdNext = false;
  let finishOld!: (response: Response) => void;
  globalThis.fetch = (async (input, init) => {
    const path = String(input);
    if (path === "/api/events") return new Response(new ReadableStream({ start(controller) {
      init?.signal?.addEventListener("abort", () => controller.close(), { once: true });
      const subscriptions = JSON.parse(String(init?.body)).subscriptions;
      lastSubscriptions = subscriptions;
      const write = (event: unknown) => controller.enqueue(new TextEncoder().encode(`data: ${JSON.stringify(event)}\n\n`));
      for (const subscription of subscriptions) {
        if (subscription.path.endsWith("/saved/events")) {
          send = (event) => write({ subscriptionId: subscription.id, event: { conversationId: "saved", ...event } });
          send({ type: "turn_snapshot", running: false, text: "Previous reply" });
          send({ type: "turn_state", running: false });
        }
        write({ subscriptionId: subscription.id, ready: true });
      }
    } }));
    if (path.includes("/agent/composer")) return Response.json({ composer: { thinkingLevel: "off", thinkingLevels: ["off"] } });
    if (path.includes("/agent/status")) return Response.json({ status: { configured: true, provider: "test", model: "synthetic" } });
    if (path.endsWith("/agent/catalog")) return Response.json({ commands: [], skills: [], extensions: [], diagnostics: [] });
    if (path.endsWith("/conversations")) return Response.json({ conversations: [{ id: "saved", title: "Answers", createdAt: stamp, updatedAt: stamp }] });
    if (path.endsWith("/saved")) { if (holdNext) { holdNext = false; return new Promise<Response>((resolve) => { finishOld = resolve; }); } return Response.json({ messages }); }
    if (path.endsWith("/saved/runtime")) return Response.json({ runtime: { sessionId: "saved", usage: { contextTokens: 42, contextWindow: 4096, contextPercent: 1, totalTokens: 42, cost: 0 }, thinkingLevel: "off", thinkingLevels: ["off"], activeTools: [], isStreaming: false, isCompacting: false } });
    if (path.endsWith("/saved/work")) return Response.json({ work: null });
    throw new Error(`Unexpected request: ${path}`);
  }) as typeof fetch;
  const chatProps = { connectedFolder: connectedFolder("workshop"), connectedFolderCustomizations: {}, contextPathRequest: null, selectedPath: null, onAgentFinished() {}, surfaceTabId: "saved", targetConversationId: "saved" };
  await dom.render(createElement(ChatPanel, chatProps));
  await dom.waitFor(() => Boolean(send) && dom.container.textContent?.includes("Previous reply") === true);
  messages = [...messages, { id: "answer", role: "user", content: "Accepted answer: CAD", createdAt: stamp }];
  await dom.act(async () => send({ type: "turn_state", running: true, turnId: "first-continuation" }));
  await dom.waitFor(() => dom.container.textContent?.includes("Accepted answer: CAD") === true);
  assert.equal(dom.container.textContent?.split("Previous reply").length, 2, "the previous final never becomes a second streaming bubble");
  await dom.act(async () => send({ type: "assistant_message", text: "First continuation response", turnId: "first-continuation" }));
  holdNext = true;
  await dom.act(async () => send({ type: "done", turnId: "first-continuation" }));
  assert.ok(finishOld);
  messages = [...messages, { id: "next-answer", role: "user", content: "Next accepted message", createdAt: stamp }];
  await dom.act(async () => { send({ type: "turn_state", running: true, turnId: "second-continuation" }); send({ type: "assistant_message", text: "Second continuation is still working", turnId: "second-continuation" }); });
  await dom.waitFor(() => dom.container.textContent?.includes("Next accepted message") === true);
  await dom.act(async () => finishOld(Response.json({ messages: [{ id: "old", role: "assistant", content: "Stale transcript", createdAt: stamp }] })));
  assert.match(dom.container.textContent ?? "", /Second continuation is still working/);
  assert.doesNotMatch(dom.container.textContent ?? "", /Stale transcript|First continuation response/);
  // Another tab reconnects the shared stream while a final transcript read
  // is pending. Its authoritative reread must inherit settlement intent.
  await dom.render(createElement(ChatPanel, { ...chatProps, active: false }));
  assert.ok(lastSubscriptions.some((item) => item.path.endsWith("/saved/events")), "a running background Chat stays subscribed");
  holdNext = true;
  await dom.act(async () => send({ type: "done", turnId: "second-continuation" }));
  const finishSettlement = finishOld;
  messages = [...messages, { id: "final", role: "assistant", content: "Persisted second continuation", createdAt: stamp }];
  const { createEventSource } = await import("../web-local/src/lib/api.js");
  let extra!: ReturnType<typeof createEventSource>;
  await dom.act(async () => { extra = createEventSource("/api/connected-folders/workshop/file-events"); });
  await dom.waitFor(() => dom.container.textContent?.includes("Persisted second continuation") === true && !dom.container.querySelector('[aria-label="Stop Worker"]'));
  await dom.act(async () => finishSettlement(Response.json({ messages: [{ id: "stale-final", role: "assistant", content: "Late settlement", createdAt: stamp }] })));
  assert.doesNotMatch(dom.container.textContent ?? "", /Late settlement/);
  assert.equal(dom.container.querySelector('[aria-label="Stop Worker"]'), null);
  await dom.waitFor(() => !lastSubscriptions.some((item) => item.path.endsWith("/saved/events")));
  await dom.act(async () => extra.close());
  await dom.settle();
});

test("file monitoring re-queries edits made while a multiplex connection drains", async (t) => {
  const { createEventSource } = await import("../web-local/src/lib/api.js");
  const dom = await createDomHarness(); const previousFetch = globalThis.fetch;
  t.after(async () => { await dom.cleanup(); globalThis.fetch = previousFetch; });
  let version = "before.txt"; let connections = 0; let reads = 0; let extra: ReturnType<typeof createEventSource> | undefined;
  t.after(() => extra?.close());
  globalThis.fetch = (async (input, init) => {
    if (String(input) === "/api/events") return new Response(new ReadableStream({ start(controller) {
      connections++;
      init?.signal?.addEventListener("abort", () => { version = "written-during-drain.txt"; controller.close(); }, { once: true });
      for (const item of JSON.parse(String(init?.body)).subscriptions) {
        if (item.path.endsWith("/file-events")) controller.enqueue(new TextEncoder().encode(`data: ${JSON.stringify({ subscriptionId: item.id, event: { type: "ready", recursive: true } })}\n\n`));
        controller.enqueue(new TextEncoder().encode(`data: ${JSON.stringify({ subscriptionId: item.id, ready: true })}\n\n`));
      }
    } }));
    reads++;
    return Response.json({ tree: [{ kind: "file", path: version, name: version }] });
  }) as typeof fetch;
  function Tree() { const state = useFolderListing({ kind: "connected-folder", id: "lab" }, ""); return createElement("output", null, state.entries.map((item) => item.name).join(",")); }
  await dom.render(createElement(Tree));
  // The first listing waited for the watcher's ready, so a later read can only come from the reconnect's ready.
  await dom.waitFor(() => reads === 1 && dom.container.textContent === "before.txt");
  await dom.act(() => { extra = createEventSource("/api/connected-folders/lab/conversations/background/events"); });
  await dom.waitFor(() => connections === 2 && dom.container.textContent === "written-during-drain.txt");
});

test("navigating inside a Connected Folder keeps its one file subscription and reads the folder shown", async (t) => {
  const dom = await createDomHarness(); const previousFetch = globalThis.fetch;
  t.after(async () => { await dom.cleanup(); globalThis.fetch = previousFetch; });
  let connections = 0; const reads: string[] = [];
  let send!: (event: unknown) => void;
  globalThis.fetch = (async (input, init) => {
    const url = String(input);
    if (url === "/api/events") return new Response(new ReadableStream({ start(controller) {
      connections++;
      init?.signal?.addEventListener("abort", () => controller.close(), { once: true });
      for (const item of JSON.parse(String(init?.body)).subscriptions) {
        send = (event) => controller.enqueue(new TextEncoder().encode(`data: ${JSON.stringify({ subscriptionId: item.id, event })}\n\n`));
        controller.enqueue(new TextEncoder().encode(`data: ${JSON.stringify({ subscriptionId: item.id, ready: true })}\n\n`));
      }
    } }));
    reads.push(new URL(url, "http://local").searchParams.get("path") ?? "");
    return Response.json({ tree: [] });
  }) as typeof fetch;
  function Tree({ path }: { path: string }) { useFolderListing({ kind: "connected-folder", id: "lab" }, path); return null; }
  await dom.render(createElement(Tree, { path: "" }));
  await dom.waitFor(() => connections === 1 && Boolean(send));
  await dom.render(createElement(Tree, { path: "Notes" }));
  await dom.render(createElement(Tree, { path: "Notes/Drafts" }));
  await dom.waitFor(() => reads.includes("Notes/Drafts"));
  await dom.act(async () => { await new Promise((resolve) => setTimeout(resolve, 50)); });
  assert.equal(connections, 1, "navigation does not rebuild the shared event connection");
  const before = reads.length;
  await dom.act(() => send({ type: "file_event", path: "Elsewhere/other.txt" }));
  await dom.act(() => send({ type: "file_event", path: "Notes/Drafts/new.txt" }));
  await dom.waitFor(() => reads.length === before + 1);
  assert.equal(reads.at(-1), "Notes/Drafts", "a change in the folder shown requeries that folder");
});

test("opening and closing a Chat beside a folder changes the event connection in place, so the folder is listed once", async (t) => {
  const { createEventSource } = await import("../web-local/src/lib/api.js");
  const dom = await createDomHarness(); const previousFetch = globalThis.fetch;
  t.after(async () => { await dom.cleanup(); globalThis.fetch = previousFetch; });
  let connections = 0; let reads = 0;
  const updates: Array<{ add?: Array<{ path: string }>; remove?: string[] }> = [];
  let open!: (item: { id: string; path: string }) => void;
  globalThis.fetch = (async (input, init) => {
    const url = String(input);
    if (url === "/api/events") return new Response(new ReadableStream({ start(controller) {
      connections++;
      init?.signal?.addEventListener("abort", () => controller.close(), { once: true });
      const write = (frame: unknown) => controller.enqueue(new TextEncoder().encode(`data: ${JSON.stringify(frame)}\n\n`));
      write({ connection: { id: "11111111-1111-4111-8111-111111111111" } });
      // As the server does: a watcher takes a moment to start, then says ready.
      open = (item) => setTimeout(() => {
        if (item.path.endsWith("/file-events")) write({ subscriptionId: item.id, event: { type: "ready", recursive: true } });
        write({ subscriptionId: item.id, ready: true });
      }, 60);
      for (const item of JSON.parse(String(init?.body)).subscriptions) open(item);
    } }));
    if (url === "/api/events/11111111-1111-4111-8111-111111111111/subscriptions") {
      const change = JSON.parse(String(init?.body));
      updates.push(change);
      for (const item of change.add ?? []) open(item);
      return new Response(null, { status: 204 });
    }
    reads++;
    return Response.json({ tree: [] });
  }) as typeof fetch;
  function Tree() { useFolderListing({ kind: "connected-folder", id: "lab" }, ""); return null; }
  await dom.render(createElement(Tree));
  await dom.waitFor(() => reads === 1);
  await dom.act(async () => { await new Promise((resolve) => setTimeout(resolve, 400)); });
  assert.equal(reads, 1, "a new watcher's folder is listed once, when its ready arrives");
  let chat!: ReturnType<typeof createEventSource>;
  let chatOpened = false;
  await dom.act(() => { chat = createEventSource("/api/connected-folders/lab/conversations/chat/events"); chat.onopen = () => { chatOpened = true; }; });
  await dom.waitFor(() => chatOpened);
  assert.deepEqual(updates.map((change) => change.add?.map((item) => item.path)), [["/api/connected-folders/lab/conversations/chat/events"]]);
  await dom.act(() => chat.close());
  await dom.waitFor(() => updates.length === 2);
  assert.equal(updates[1]!.remove?.length, 1);
  await dom.act(async () => { await new Promise((resolve) => setTimeout(resolve, 400)); });
  assert.equal(connections, 1, "the connection stays open");
  assert.equal(reads, 1, "the folder's watcher was not reopened, so it is not listed again");
});

test("each folder shown with a new watcher is listed once, waiting briefly for its ready", async (t) => {
  const dom = await createDomHarness(); const previousFetch = globalThis.fetch;
  t.after(async () => { await dom.cleanup(); globalThis.fetch = previousFetch; });
  const reads: string[] = [];
  let silent = false;
  globalThis.fetch = (async (input, init) => {
    const url = new URL(String(input), "http://local");
    if (url.pathname.endsWith("/events")) return new Response(new ReadableStream({ start(controller) {
      init?.signal?.addEventListener("abort", () => controller.close(), { once: true });
      if (!silent) setTimeout(() => controller.enqueue(new TextEncoder().encode(`data: ${JSON.stringify({ type: "ready", recursive: false })}\n\n`)), 80);
    } }), { headers: { "content-type": "text/event-stream" } });
    reads.push(url.searchParams.get("path") ?? "");
    return Response.json({ tree: [] });
  }) as typeof fetch;
  function Tree({ path }: { path: string }) { useFolderListing({ kind: "standard", id: "home" }, path); return null; }
  const pause = (ms: number) => dom.act(async () => { await new Promise((resolve) => setTimeout(resolve, ms)); });
  await dom.render(createElement(Tree, { path: "" }));
  await pause(30);
  assert.deepEqual(reads, [], "the first listing waits for the new watcher");
  await dom.waitFor(() => reads.length === 1);
  await dom.render(createElement(Tree, { path: "Documents" }));
  await dom.waitFor(() => reads.length === 2);
  await pause(400);
  assert.deepEqual(reads, ["", "Documents"], "one listing per folder shown, not one now and another at ready");
  // A watcher that never says ready holds the listing back only briefly.
  silent = true;
  await dom.render(createElement(Tree, { path: "Documents/Drafts" }));
  await pause(150);
  assert.equal(reads.length, 2);
  await dom.waitFor(() => reads.length === 3);
  await pause(400);
  assert.deepEqual(reads, ["", "Documents", "Documents/Drafts"]);
});

test("a folder whose watcher fails to start is listed at once, and so is the next folder in it", async (t) => {
  const dom = await createDomHarness(); const previousFetch = globalThis.fetch;
  t.after(async () => { await dom.cleanup(); globalThis.fetch = previousFetch; });
  const reads: string[] = [];
  globalThis.fetch = (async (input, init) => {
    const url = String(input);
    if (url === "/api/events") return new Response(new ReadableStream({ start(controller) {
      init?.signal?.addEventListener("abort", () => controller.close(), { once: true });
      const write = (frame: unknown) => controller.enqueue(new TextEncoder().encode(`data: ${JSON.stringify(frame)}\n\n`));
      write({ connection: { id: "22222222-2222-4222-8222-222222222222" } });
      // As the server answers a watcher that could not start: an error, then the channel closes.
      for (const item of JSON.parse(String(init?.body)).subscriptions) {
        write({ subscriptionId: item.id, error: { status: 404, message: "Connected Folder changed while opening file monitoring." } });
        write({ subscriptionId: item.id, closed: true });
      }
    } }));
    reads.push(new URL(url, "http://local").searchParams.get("path") ?? "");
    return Response.json({ tree: [] });
  }) as typeof fetch;
  function Tree({ path }: { path: string }) { useFolderListing({ kind: "connected-folder", id: "moved" }, path); return null; }
  const pause = (ms: number) => dom.act(async () => { await new Promise((resolve) => setTimeout(resolve, ms)); });
  const started = Date.now();
  await dom.render(createElement(Tree, { path: "" }));
  await dom.waitFor(() => reads.length === 1);
  assert.ok(Date.now() - started < firstListingWaitMs, "the first listing does not wait for a ready that will not come");
  const navigated = Date.now();
  await dom.render(createElement(Tree, { path: "Notes" }));
  await dom.waitFor(() => reads.length === 2);
  assert.ok(Date.now() - navigated < firstListingWaitMs, "nor does the next folder in it");
  await pause(firstListingWaitMs + 100);
  assert.deepEqual(reads, ["", "Notes"]);
});
