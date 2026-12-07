import assert from "node:assert/strict";
import test from "node:test";
import { createRequire, registerHooks } from "node:module";

// The shared chat draws Fluent icons; Node cannot import that package by name, so stand them in.
const iconNames = Object.keys(createRequire(import.meta.url)("@fluentui/react-icons")).filter((name) => /^[A-Za-z_$][\w$]*$/.test(name));
import { createElement } from "react";
import { createDomHarness } from "./support/dom.js";

test("fold history pins replies, preserves per-chat drafts, and ignores late reads after navigation", async (t) => {
  const dom = await createDomHarness();
  const originalFetch = globalThis.fetch;
  const assets = registerHooks({
    resolve(specifier, context, next) {
      return specifier === "@fluentui/react-icons" ? { url: "test:agent-icons", shortCircuit: true } : next(specifier, context);
    },
    load(url, context, next) {
      if (url === "test:agent-icons") return { format: "module", source: iconNames.map((name) => `export const ${name}=${name === "bundleIcon" ? "(filled)=>filled" : "()=>null"};`).join("\n"), shortCircuit: true };
      return /\.(png|svg)$/.test(url) ? { format: "module", source: `export default ${JSON.stringify(url)};`, shortCircuit: true } : next(url, context);
    },
  });
  t.after(async () => { await dom.cleanup(); globalThis.fetch = originalFetch; assets.deregister(); });
  let hidden = 0;
  const setup: string[] = [];
  Object.assign(window, { ampleFileDesktop: { api: {}, ampleFileAgent: { openAiModelsSettings: (destination: string) => setup.push(destination), hide: () => { hidden++; }, onStaged: () => () => {} } } });
  let running = false;
  let delayOld = false;
  let finishOld: (() => void) | null = null;
  let failSend = false;
  let emptyDesktop = false;
  let outline = [{ id: "worker", name: "Writing", connectedFolderRoot: "/writing" }];
  let outlineReads = 0;
  let announceRegistryChange: (() => void) | null = null;
  const sent: Record<string, unknown>[] = [];
  const chats = [
    { id: "newer", title: "Workshop plan", children: [{ path: ["review"], title: "Review Quotes", status: "Question", harness: "Codex", model: "Astra" }], updatedAt: "2026-09-11T19:00:00Z" },
    { id: "older", title: "Field notes", updatedAt: "2026-09-10T16:00:00Z" },
  ];
  const json = (value: unknown, status = 200) => new Response(JSON.stringify(value), { status, headers: { "content-type": "application/json" } });
  globalThis.fetch = async (input, init) => {
    const url = new URL(String(input), "http://localhost");
    if (url.pathname.endsWith("/events") || url.pathname.endsWith("/control-events")) {
      return new Response(new ReadableStream({ start(controller) {
        const subscriptions = JSON.parse(String(init?.body ?? "{}")).subscriptions ?? [];
        const control = subscriptions.find((item: { path: string }) => item.path === "/api/amplefile-agent/control-events");
        if (control) announceRegistryChange = () => controller.enqueue(new TextEncoder().encode(`data: ${JSON.stringify({ subscriptionId: control.id, event: { type: "connected-folders" } })}\n\n`));
        init?.signal?.addEventListener("abort", () => { if (control) announceRegistryChange = null; controller.close(); }, { once: true });
      } }), { headers: { "content-type": "text/event-stream" } });
    }
    if (url.pathname === "/api/amplefile-agent/conversations/newer/children") {
      assert.deepEqual(url.searchParams.getAll("child"), ["review"]);
      return json({ child: { id: "review", title: "Review Quotes", harness: "Codex", model: "Astra", status: "completed" },
        prompt: "Read the quotes.", children: [], questions: [], steps: [{ id: "reply", title: "Reply", text: "Both include tax." }] });
    }
    if (url.pathname === "/api/connected-folders/outline") { outlineReads++; return json({ connectedFolders: outline }); }
    if (url.pathname === "/api/amplefile-agent/summary") {
      assert.equal(url.searchParams.get("view"), "popover");
      const conversations = emptyDesktop ? [] : chats.map((chat) => ({ ...chat, requestState: chat.id === "newer" && running ? "working" : "done" }));
      if (emptyDesktop && !url.searchParams.has("conversationId")) return json({ available: true, conversations, conversation: null, state: "idle", latestRequest: null });
      const id = url.searchParams.get("conversationId") ?? "newer";
      return json({ available: true, conversations, transcriptRevision: id, conversation: chats.find((chat) => chat.id === id), state: "idle", latestRequest: {
        taskId: `task-${id}`, conversationId: id, phase: id === "newer" && running ? "working" : "done",
        startedAt: new Date().toISOString(), endedAt: null, error: null, content: "Test", attachments: [], dispositions: [], actions: [], children: [], reply: null,
      } });
    }
    if (url.pathname.endsWith("/runtime")) return json({ runtime: { thinkingLevel: "medium", thinkingLevels: ["low", "medium"] } });
    if (url.pathname.endsWith("/work")) return json({ work: null });
    if (url.pathname === "/api/agent/composer") return json({ composer: { model: { id: "model", name: "Test model" }, thinkingLevel: "medium", thinkingLevels: ["low", "medium"] } });
    if (url.pathname === "/api/amplefile-agent/messages") {
      const body = JSON.parse(String(init?.body)); sent.push(body);
      if (failSend) return json({ error: "Connect Your AI.", code: "connect_ai_required" }, 409);
      if (body.newConversation) chats.unshift({ id: "created", title: "First chat", updatedAt: new Date().toISOString() });
      return json({ conversationId: body.conversationId ?? "created", taskId: "sent-task" });
    }
    if (url.pathname.startsWith("/api/amplefile-agent/conversations/")) {
      const id = url.pathname.split("/").at(-1);
      if (id === "older" && delayOld) await new Promise<void>((resolve) => { finishOld = resolve; });
      return json({ messages: [
        { id: `message-${id}`, role: "user", content: `Transcript ${id}`, createdAt: new Date().toISOString() },
        ...(id === "newer" ? [{ id: "compacted", role: "system", kind: "context_compaction", content: "Conversation context compacted.", createdAt: new Date().toISOString() }] : []),
      ] });
    }
    throw new Error(`Unexpected request: ${url.pathname}`);
  };
  const { PopoverApp } = await import("../web-local/src/popover/PopoverApp.js");
  const click = async (selector: string) => { const element = dom.container.querySelector<HTMLButtonElement>(selector); assert.ok(element, selector); await dom.act(() => element.click()); };
  const input = async (selector: string, value: string) => {
    const element = dom.container.querySelector<HTMLInputElement | HTMLTextAreaElement>(selector)!;
    await dom.act(() => {
      const prototype = element.tagName === "TEXTAREA" ? window.HTMLTextAreaElement.prototype : window.HTMLInputElement.prototype;
      Object.getOwnPropertyDescriptor(prototype, "value")!.set!.call(element, value);
      element.dispatchEvent(new Event("input", { bubbles: true }));
    });
  };
  const openHistory = () => click('[aria-controls="agent-chat-history"]');
  const choose = async (title: string) => {
    const row = [...dom.container.querySelectorAll<HTMLButtonElement>(".agent-chat-row")].find((button) => button.textContent?.includes(title));
    assert.ok(row, title); await dom.act(() => row.click());
  };
  await dom.render(createElement(PopoverApp));
  await dom.waitFor(() => dom.container.textContent?.includes("Transcript newer") === true);
  assert.match(dom.container.querySelector(".work-continuation")!.textContent!, /Conversation context compacted/);
  await dom.waitFor(() => outlineReads > 0 && announceRegistryChange !== null);
  await input("textarea", "Workshop draft");
  await openHistory();
  assert.equal(document.activeElement?.getAttribute("aria-label"), "Search chats");
  const disclosure = dom.container.querySelector<HTMLButtonElement>('[aria-label="Show Children of Workshop plan"]')!;
  assert.equal(disclosure.getAttribute("aria-expanded"), "false");
  assert.match(dom.container.querySelector(".agent-chat-row")!.textContent!, /Workshop plan.*Question/);
  await dom.act(() => disclosure.click());
  assert.match(dom.container.querySelector(".agent-child-row")!.textContent!, /Question · Codex · Astra/);
  await click(".agent-child-row button");
  await dom.waitFor(() => dom.container.querySelector(".child-work-view")?.textContent?.includes("Both include tax.") === true);
  assert.equal(dom.container.querySelector(".popover-chat-title")?.textContent, "Review Quotes");
  assert.equal(dom.container.querySelector(".child-breadcrumb")?.textContent, "Workshop plan");
  await click('[aria-label="Back to Parent Chat"]');
  assert.equal(dom.container.querySelector(".child-work-view"), null);
  await openHistory();
  await input('input[type="search"]', "Field");
  assert.equal(dom.container.querySelectorAll(".agent-chat-row").length, 1);
  await choose("Field notes");
  await dom.waitFor(() => dom.container.textContent?.includes("Transcript older") === true);
  assert.equal(dom.container.querySelector(".work-continuation"), null, "compaction notices stay with their own Chat");
  assert.equal(dom.container.querySelector("textarea")?.value, "");
  await input("textarea", "@Writing, reply to old notes");
  failSend = true;
  await click(".composer-action");
  assert.equal(dom.container.querySelector("textarea")?.value, "@Writing, reply to old notes");
  assert.deepEqual(setup, ["connect"]);
  assert.deepEqual(sent[0].addressedConnectedFolderIds, ["worker"]);
  // A registry change between an uncertain send and its retry changes only
  // the context hint; it must never create a second acceptance identity.
  const priorOutlineReads = outlineReads;
  outline = [];
  await dom.waitFor(() => announceRegistryChange !== null);
  await dom.act(() => announceRegistryChange!());
  await dom.waitFor(() => outlineReads > priorOutlineReads);
  failSend = false;
  await click(".composer-action");
  assert.equal(sent[0].conversationId, "older");
  assert.equal(sent[1].requestId, sent[0].requestId, "retry retains the same acceptance identity");
  assert.equal(sent[1].userMessageId, sent[0].userMessageId);
  assert.equal(sent[1].addressedConnectedFolderIds, undefined, "the removed Worker is no longer a context hint");
  await input("textarea", "Field draft");
  await openHistory(); await choose("Workshop plan");
  await dom.waitFor(() => dom.container.textContent?.includes("Transcript newer") === true);
  assert.equal(dom.container.querySelector("textarea")?.value, "Workshop draft");

  // An old transcript request finishes after New chat: it must not replace it.
  delayOld = true;
  await openHistory(); await choose("Field notes");
  await dom.waitFor(() => finishOld !== null);
  await click('[aria-label="New Chat"]');
  await dom.act(() => finishOld!());
  assert.equal(dom.container.querySelector(".popover-chat-title")?.textContent, "New Chat");
  assert.equal(dom.container.querySelector('[role="alert"]'), null);
  assert.equal(dom.container.querySelector("textarea")?.value, "");
  assert.equal(dom.container.textContent?.includes("Transcript older"), false);
  delayOld = false;
  await input("textarea", "New draft");
  await openHistory(); await choose("Field notes");
  await dom.waitFor(() => dom.container.textContent?.includes("Transcript older") === true);
  assert.equal(dom.container.querySelector("textarea")?.value, "Field draft");
  running = true;
  await openHistory(); await choose("Workshop plan");
  await dom.waitFor(() => dom.container.querySelector('[aria-label="Stop"]'));
  await click('[aria-label="New Chat"]');
  assert.equal(dom.container.querySelector("textarea")?.value, "New draft");
  assert.ok(dom.container.querySelector(".agent-background-work"), "running Chat remains reachable");
  await click(".agent-background-work");
  await dom.waitFor(() => dom.container.querySelector('[aria-label="Stop"]'));
  await openHistory(); await dom.press("Escape");
  assert.equal(hidden, 0, "Escape closes history first");
  await dom.press("Escape"); assert.equal(hidden, 1);

  emptyDesktop = true; running = false;
  await dom.render(createElement(PopoverApp, { key: "empty-desktop" }));
  await dom.waitFor(() => dom.container.querySelector(".popover-chat-title")?.textContent === "New Chat");
  emptyDesktop = false; // Another surface starts a Chat before this draft sends.
  await input("textarea", "Start my own chat");
  await click(".composer-action");
  assert.equal(sent.at(-1)!.newConversation, true, "an initially empty desktop also pins a fresh conversation");
  assert.equal(sent.at(-1)!.conversationId, undefined);
});
