import assert from "node:assert/strict";
import test, { type TestContext } from "node:test";
import { createRequire, registerHooks } from "node:module";
import { createElement } from "react";
import { createDomHarness } from "./support/dom.js";
import type { ChatStreamEvent, LocalEventStream } from "../web-local/src/types.js";

const conversationId = "agent-chat";
const request = {
  taskId: "task-1", conversationId, phase: "working", startedAt: new Date().toISOString(), endedAt: null, error: null,
  content: "Plan the week", attachments: [], dispositions: [], actions: [], children: [], reply: null,
};

async function agentHarness(
  t: TestContext,
  transcript: unknown[] = [{ id: "ask", role: "user", content: "Plan the week", createdAt: "2026-10-11T12:00:00Z" }],
  latestRequest: unknown = request,
  overrideApi?: (path: string, options: { method?: string; body?: unknown }) => unknown,
) {
  const dom = await createDomHarness();
  const realApi = await import("../web-local/src/lib/api.js");
  const streams = new Map<string, LocalEventStream>();
  const api = async (path: string, options: { method?: string; body?: unknown } = {}) => {
    const overridden = overrideApi?.(path, options);
    if (overridden !== undefined) return overridden;
    const latest = typeof latestRequest === "function" ? latestRequest() : latestRequest;
    if (path.startsWith("/api/amplefile-agent/summary")) return { conversations: [{ id: conversationId, title: "Plan the week", updatedAt: "2026-10-11T12:00:00Z", requestState: "working" }], available: true, conversation: { id: conversationId, title: "Plan the week" }, state: latest ? "running" : "idle", latestRequest: latest };
    if (path.split("?")[0] === `/api/amplefile-agent/conversations/${conversationId}`) return { messages: transcript };
    if (path.endsWith("/runtime")) return { runtime: null };
    if (path.endsWith("/work")) return { work: null };
    if (path.startsWith("/api/agent/composer")) return { composer: null };
    if (path === "/api/connected-folders/outline") return { connectedFolders: [] };
    throw new Error(`Unexpected request: ${path}`);
  };
  const mocked = { ...realApi, api, createEventSource(path: string) {
    const stream: LocalEventStream = { onmessage: null, onopen: null, onerror: null, lastEventId: "", close() {} };
    streams.set(path, stream); return stream;
  } };
  const scope = globalThis as unknown as Record<string, unknown>; scope.__agentChatApi = mocked;
  const iconNames = Object.keys(createRequire(import.meta.url)("@fluentui/react-icons")).filter((name) => /^[A-Za-z_$][\w$]*$/.test(name));
  const hook = registerHooks({
    resolve(specifier, context, next) {
      if (specifier === "@fluentui/react-icons") return { url: "test:agent-chat-icons", shortCircuit: true };
      const result = next(specifier, context);
      return result.url.endsWith("/web-local/src/lib/api.ts") ? { url: "test:agent-chat-api", shortCircuit: true } : result;
    },
    load(url, context, next) {
      if (url === "test:agent-chat-icons") return { format: "module", source: iconNames.map((name) => `export const ${name}=${name === "bundleIcon" ? "(filled)=>filled" : "()=>null"};`).join("\n"), shortCircuit: true };
      if (url === "test:agent-chat-api") return { format: "module", source: Object.keys(mocked).map((name) =>
        `export const ${name}=${name === "api" || name === "createEventSource" ? `(...args)=>globalThis.__agentChatApi.${name}(...args)` : `globalThis.__agentChatApi.${name}`};`).join("\n"), shortCircuit: true };
      if (/\.(?:png|svg)(?:\?|$)/u.test(url)) return { format: "module", source: `export default ${JSON.stringify(url)};`, shortCircuit: true };
      return next(url, context);
    },
  });
  t.after(async () => { await dom.cleanup(); hook.deregister(); delete scope.__agentChatApi; });
  const { PopoverApp } = await import("../web-local/src/popover/PopoverApp.js");
  await dom.render(createElement(PopoverApp));
  const path = `/api/amplefile-agent/conversations/${conversationId}/events`;
  await dom.waitFor(() => streams.has(path));
  const stream = streams.get(path)!;
  const emit = async (value: Omit<ChatStreamEvent, "conversationId">) => {
    await dom.act(async () => { stream.onmessage?.({ data: JSON.stringify({ conversationId, ...value }) }); await Promise.resolve(); });
    await dom.settle();
  };
  return { dom, emit, stream, streams };
}

test("the AmpleFile Agent keeps live progress open and folds it when the final reply arrives", async (t) => {
  const { dom, emit } = await agentHarness(t);
  await emit({ type: "turn_state", running: true, turnId: "turn-1" });
  await emit({ type: "assistant_thinking", turnId: "turn-1", thinkingPhase: "start", workTrailId: "thinking:1", order: 0 });
  await emit({ type: "assistant_thinking", turnId: "turn-1", text: "Checking the folders first.", workTrailId: "thinking:1", order: 0 });
  await emit({ type: "tool", turnId: "turn-1", workTrailId: "tool:list", toolName: "bash", message: "Running", detail: "amplefile connected-folders list", phase: "running", order: 1 });
  assert.ok(dom.container.querySelector(".work-steps.running.open"), "the steps stay open while the turn works");
  assert.equal(dom.container.querySelectorAll(".work-step.thinking").length, 1);
  assert.equal(dom.container.querySelectorAll(".work-step.tool").length, 1);

  await emit({ type: "tool", turnId: "turn-1", workTrailId: "tool:list", toolName: "bash", message: "Ran", detail: "amplefile connected-folders list", phase: "complete", order: 1 });
  assert.equal(dom.container.querySelectorAll(".work-step.tool").length, 1, "an update replaces its row");
  assert.ok(dom.container.querySelector(".work-step.tool.complete"));

  const progress = "I’ll check the files.";
  const answer = "Here is the plan.";
  await emit({ type: "assistant_delta", turnId: "turn-1", text: progress, order: 2 });
  await emit({ type: "tool", turnId: "turn-1", workTrailId: "tool:read", toolName: "read", message: "Read", phase: "complete", order: 3 });
  assert.match(dom.container.querySelector(".work-steps.running.open")?.textContent ?? "", /I’ll check the files\./);
  assert.equal(dom.container.querySelector(".popover-live-reply > .message-body"), null);

  const content = `${progress}\n\n${answer}`;
  await emit({ type: "assistant_message", turnId: "turn-1", text: content, assistantPresentation: { version: 1, truncated: false,
    segments: [{ start: 0, end: progress.length, kind: "progress", order: 2 }, { start: progress.length + 2, end: content.length, kind: "final", order: 4 }] } });
  assert.equal(dom.container.querySelector(".popover-live-reply > .message-body")?.textContent, answer);
  assert.ok(dom.container.querySelector(".work-steps.settled"));
});

test("streaming with Chats closed does no date grouping, and opening Chats groups the saved conversations", async t => {
  let dateReads = 0;
  const conversations = Array.from({ length: 100 }, (_, i) => ({
    id: i ? `saved-${i}` : conversationId, title: `Saved Chat ${i}`,
    get updatedAt() { dateReads++; return "2020-01-02T12:00:00Z"; },
  }));
  const { dom, emit } = await agentHarness(t, undefined, request, path => {
    if (path.startsWith("/api/amplefile-agent/summary")) return {
      available: true, conversations, conversation: { id: conversationId, title: "Current Chat" }, latestRequest: request,
    };
  });
  dateReads = 0;
  for (let i = 0; i < 10; i++) await emit({ type: "assistant_delta", text: " words", order: 0 });
  assert.equal(dateReads, 0, "streaming ten frames leaves the closed Chat list alone");
  await dom.act(() => dom.container.querySelector<HTMLButtonElement>('[aria-controls="agent-chat-history"]')!.click());
  assert.equal(dom.container.querySelectorAll('[aria-label="Older"] .agent-chat-row').length, 100);
});

test("a saved reply keeps its progress with the folded tools and displays its final answer once", async (t) => {
  const progress = "Checking the files.";
  const answer = "Here is the plan.";
  const content = `${progress}\n\n${answer}`;
  const { dom } = await agentHarness(t, [
    { id: "ask", role: "user", content: "Plan the week", createdAt: "2026-10-11T12:00:00Z" },
    { id: "reply", role: "assistant", content, createdAt: "2026-10-11T12:01:00Z",
      assistantPresentation: { version: 1, truncated: false, segments: [
        { start: 0, end: progress.length, kind: "progress", order: 0 },
        { start: progress.length + 2, end: content.length, kind: "final", order: 2 },
      ] },
      workTrail: [{ kind: "tool", toolName: "read", text: "Read", detail: "notes.md", phase: "complete", order: 1 }] },
  ], null);
  await dom.waitFor(() => Boolean(dom.container.querySelector(".work-steps-summary")));
  assert.equal(dom.container.querySelector(".popover-message.assistant .message-body")?.textContent, answer);
  await dom.act(() => dom.container.querySelector<HTMLButtonElement>(".work-steps-summary")!.click());
  const steps = [...dom.container.querySelectorAll(".popover-message.assistant .work-step")];
  assert.match(steps[0]?.textContent ?? "", /Checking the files\./);
  assert.match(steps[1]?.textContent ?? "", /notes\.md/);
});

test("a saved Stop before any reply shows only the interruption notice", async (t) => {
  const { dom } = await agentHarness(t, [
    { id: "stopped", role: "assistant", turnId: request.taskId, content: "The agent was stopped before it completed a response.", createdAt: "2026-10-11T12:01:00Z",
      interruption: { reason: "cancelled", partialResponse: false, retryAttempts: 0, message: "The agent was stopped before it completed this response." } },
  ], { ...request, phase: "stopped", endedAt: "2026-10-11T12:01:00Z" });
  await dom.waitFor(() => dom.container.textContent?.includes("Response Stopped") === true);
  assert.match(dom.container.querySelector(".popover-message.assistant")?.textContent ?? "", /Response Stopped/);
  assert.equal(dom.container.querySelector(".popover-message.assistant .message-body"), null);
  assert.doesNotMatch(dom.container.textContent ?? "", /Stopped before it finished\./);
});

test("stopped progress remains readable on reopening a Chat that has no final answer", async t => {
  const content = "I found the schedule and will read the dates.";
  const { dom } = await agentHarness(t, [{
    id: "stopped", role: "assistant", turnId: request.taskId, content, createdAt: "2026-10-11T12:01:00Z",
    assistantPresentation: { version: 1, truncated: false, segments: [{ start: 0, end: content.length, kind: "progress", order: 0 }] },
    workTrail: [{ kind: "tool", toolName: "read", text: "Reading", detail: "schedule.md", phase: "interrupted", order: 1 }],
    interruption: { reason: "cancelled", partialResponse: true, retryAttempts: 0 },
  }], { ...request, phase: "stopped", endedAt: "2026-10-11T12:01:00Z" });
  await dom.waitFor(() => dom.container.textContent!.includes("Response Stopped"));
  assert.ok(dom.container.textContent!.includes(content));
  assert.equal(dom.container.textContent!.split("schedule.md").length - 1, 1);
});

test("returning from Chats follows the current running step", async t => {
  const { dom, emit } = await agentHarness(t);
  await emit({ type: "turn_snapshot", turnId: request.taskId, running: true, text: "", presentation: {
    text: "", truncated: false, workTrail: [{ id: "sleep", kind: "tool", toolName: "bash", text: "Running", detail: "/bin/zsh -lc 'sleep 60'", phase: "running" }],
  } });
  const list = dom.container.querySelector<HTMLElement>(".popover-transcript")!;
  Object.defineProperties(list, { clientHeight: { value: 590 }, scrollHeight: { value: 1180 } });
  const button = (name: string) => [...dom.container.querySelectorAll("button")].find(b => (b.getAttribute("aria-label") ?? b.textContent?.trim()) === name);
  await dom.act(() => { list.scrollTop = 12; list.dispatchEvent(new Event("scroll")); });
  assert.ok(button("Latest"));
  await dom.act(() => button("Chats")!.click());
  await dom.act(() => button("Back to Chat")!.click());
  assert.ok(list.scrollTop + list.clientHeight >= list.scrollHeight);
  assert.equal(button("Latest"), undefined);
  await dom.act(() => button("Running sleep 60")!.click());
  assert.equal(list.querySelector("pre")?.textContent, "/bin/zsh -lc 'sleep 60'");
});

test("a recorded handoff with no child outcome does not claim the Worker finished", async t => {
  const { dom } = await agentHarness(t, undefined, {
    ...request, phase: "failed", error: "The handoff was interrupted.",
    actions: [{ command: "chat.send", connectedFolderName: "Invoices", taskId: "unknown-child" }],
  });
  await dom.waitFor(() => dom.container.textContent!.includes("Invoices"));
  assert.match(dom.container.querySelector('[aria-label="Delegated Work"]')!.textContent!, /InvoicesOutcome Unknown/);
});

test("an older partial AmpleFile Agent reply keeps its interruption after a later reply", async (t) => {
  const { dom } = await agentHarness(t, [
    { id: "partial", role: "assistant", content: "I found two notes.", createdAt: "2026-10-11T12:01:00Z",
      interruption: { reason: "assistant_error", partialResponse: true, retryAttempts: 0, message: "Check your model access and try again." } },
    { id: "reply", role: "assistant", content: "The new plan is ready.", createdAt: "2026-10-11T12:03:00Z" },
  ], null);
  const replies = () => dom.container.querySelectorAll(".popover-message.assistant");
  await dom.waitFor(() => replies().length === 2);
  assert.match(replies()[0]!.textContent!, /I found two notes.*Response Failed/s);
  assert.match(replies()[0]!.querySelector(".turn-interruption")!.textContent!, /Check your model access and try again\./);
  assert.equal(replies()[1]!.querySelector(".turn-interruption"), null);
});

test("the open popover refreshes the Agent's model on a Settings change", async (t) => {
  let name = "First Model";
  const { dom, streams } = await agentHarness(t, undefined, null, (path) =>
    path.endsWith("/runtime") ? { runtime: { model: { provider: "codex", id: name, name }, thinkingLevels: [], thinkingLevel: "off" } } : undefined);
  const model = () => dom.container.querySelector('button[aria-label^="Change the model"]')?.textContent;
  await dom.waitFor(() => model() === "First Model");
  name = "Second Model";
  await dom.act(() => streams.get("/api/amplefile-agent/control-events")!.onmessage?.({ data: '{"type":"models"}' }));
  await dom.waitFor(() => model() === "Second Model");
});

test("choosing a model in the popover saves it for the AmpleFile Agent", async t => {
  const models = ["Alpha", "Beta"].map(name => ({ provider: "codex", id: name, name, authConfigured: true }));
  let selected = models[0]!;
  const saves: unknown[] = [];
  const { dom } = await agentHarness(t, undefined, null, (path, options) => {
    if (path === "/api/agent/models?scope=agent") return { models, status: { configured: true, provider: "codex", model: selected.id } };
    if (path.endsWith("/runtime")) return { runtime: { model: selected, thinkingLevels: [], thinkingLevel: "off" } };
    if (path === "/api/agent/model-defaults" && options.method === "PUT") {
      saves.push(options.body);
      selected = models[1]!;
      return {};
    }
  });
  const trigger = () => dom.container.querySelector<HTMLButtonElement>('button[aria-label^="Change the model"]')!;
  await dom.waitFor(() => trigger()?.textContent === "Alpha");
  await dom.act(() => trigger().click());
  const beta = () => Array.from(dom.container.querySelectorAll<HTMLButtonElement>('[role="option"]')).find(option => option.textContent === "Beta");
  await dom.waitFor(() => Boolean(beta()));
  await dom.act(() => beta()!.click());
  await dom.waitFor(() => trigger().textContent === "Beta");
  assert.deepEqual(saves, [{ target: { kind: "agent" }, choice: { provider: "codex", model: "Beta" } }]);
});

test("a relative link in an AmpleFile Agent reply is plain text, so a click cannot navigate the popover away", async (t) => {
  const { dom } = await agentHarness(t, [
    { id: "ask", role: "user", content: "Where are the notes?", createdAt: "2026-10-11T12:00:00Z" },
    { id: "answer", role: "assistant", content: "They are in [notes.md](notes.md); background at [the site](https://example.com/guide).", createdAt: "2026-10-11T12:00:01Z" },
  ], null);
  await dom.waitFor(() => /They are in/.test(dom.container.textContent ?? ""));
  const anchors = [...dom.container.querySelectorAll<HTMLAnchorElement>(".popover-message a")];
  assert.deepEqual(anchors.map((anchor) => anchor.getAttribute("href")), ["https://example.com/guide"]);
  assert.equal(anchors[0]!.target, "_blank");
  assert.match(dom.container.querySelector(".popover-message.assistant")?.textContent ?? "", /notes\.md/);
});

test("the popover announces a turn's start and end, without reading every streamed frame", async (t) => {
  const { dom, emit } = await agentHarness(t);
  await emit({ type: "turn_state", running: true, turnId: "turn-1" });
  await emit({ type: "assistant_delta", turnId: "turn-1", text: "Streaming text", order: 0 });
  const transcript = dom.container.querySelector(".popover-transcript")!;
  assert.equal(transcript.getAttribute("aria-live"), null, "the transcript is not re-read as it streams");
  const live = [...dom.container.querySelectorAll('[aria-live="polite"], [role="status"]')].filter((node) => !node.closest("[hidden]"));
  assert.ok(live.every((node) => !node.textContent?.includes("Streaming text")));

  const { TurnAnnouncer, chatTurnStatus } = await import("../web-local/src/components/chat/TurnAnnouncer.js");
  const host = document.createElement("div"); document.body.append(host);
  const { createRoot } = await import("react-dom/client");
  const root = createRoot(host);
  const say = async (conversationKey: string, status: Parameters<typeof TurnAnnouncer>[0]["status"]) => {
    await dom.act(() => root.render(createElement(TurnAnnouncer, { conversationKey, status, who: "The AmpleFile Agent" })));
    return host.textContent;
  };
  assert.equal(await say("one", "replied"), "", "what a conversation shows when it opens is not news");
  assert.equal(await say("one", "question"), "", "an ending is spoken only when it follows work");
  assert.equal(await say("one", "working"), "The AmpleFile Agent is working.");
  assert.equal(await say("one", "handed_off"), "The AmpleFile Agent handed work to Connected Folders and is waiting on it.");
  assert.equal(await say("one", "question"), "The AmpleFile Agent has a question for you.");
  assert.equal(await say("one", "working"), "The AmpleFile Agent is working.");
  assert.equal(await say("one", "failed"), "The AmpleFile Agent could not finish.");
  assert.equal(await say("one", "working"), "The AmpleFile Agent is working.");
  assert.equal(await say("two", null), "", "opening another conversation resets without speaking");
  assert.equal(await say("two", "failed"), "", "the first status read after opening is a silent baseline");
  assert.equal(await say("two", "working"), "The AmpleFile Agent is working.");
  assert.equal(await say("two", "stopped"), "The AmpleFile Agent stopped.");
  // A Worker Chat reads its outcome from the durable request, then the last reply.
  assert.equal(chatTurnStatus(true, "done", undefined), "working");
  assert.equal(chatTurnStatus(false, "waiting", undefined), "question");
  assert.equal(chatTurnStatus(false, "partial", undefined), "partial");
  assert.equal(chatTurnStatus(false, null, { id: "r", role: "assistant", content: "", createdAt: "", interruption: { reason: "cancelled", message: "", retryAttempts: 0, provider: null, model: null, activities: [] } }), "stopped");
  assert.equal(chatTurnStatus(false, null, { id: "r", role: "assistant", content: "", createdAt: "", interruption: { reason: "provider_error", message: "", retryAttempts: 0, provider: null, model: null, activities: [] } }), "failed");
  assert.equal(chatTurnStatus(false, null, { id: "r", role: "assistant", content: "Done", createdAt: "" }), "replied");
  await dom.act(() => root.unmount());
});

test("AmpleFile Agent replies render GitHub tables and one line per hard break, like Worker replies", async (t) => {
  const { dom } = await agentHarness(t, [
    { id: "ask", role: "user", content: "Compare them", createdAt: "2026-10-11T12:00:00Z" },
    { id: "answer", role: "assistant", content: "| Quote | Total |\n|---|---|\n| North | 4,200 |\n\nFirst line  \nSecond line", createdAt: "2026-10-11T12:00:01Z" },
  ], null);
  await dom.waitFor(() => Boolean(dom.container.querySelector(".popover-message.assistant table")));
  assert.equal(dom.container.querySelector(".popover-message.assistant td")?.textContent, "North");
  const paragraph = [...dom.container.querySelectorAll(".popover-message.assistant p")].find((item) => item.querySelector("br"))!;
  assert.ok(paragraph, "a hard break is a <br>");
  assert.equal(paragraph.innerHTML, "First line<br>Second line", "no newline is left after the break to draw a blank line");
});

for (const phase of ["done", "needs_you", "failed", "stopped", "handed_off"] as const) {
  test(`choosing a saved AmpleFile Agent chat whose last request is ${phase} announces nothing`, async (t) => {
    const dom = await createDomHarness();
    const realApi = await import("../web-local/src/lib/api.js");
    const stamp = "2026-10-11T12:00:00Z";
    const ended = { ...request, conversationId: "second", phase, endedAt: phase === "handed_off" ? null : stamp };
    const api = async (path: string) => {
      if (path.startsWith("/api/amplefile-agent/summary?")) {
        const conversations = [
          { id: "first", title: "First chat", updatedAt: stamp, requestState: null },
          { id: "second", title: "Second chat", updatedAt: stamp, requestState: phase },
        ];
        const second = new URL(path, "http://localhost").searchParams.get("conversationId") === "second";
        return { available: true, conversations, conversation: conversations[second ? 1 : 0], state: "idle", latestRequest: second ? ended : null };
      }
      if (path.split("?")[0] === "/api/amplefile-agent/conversations/first") return { messages: [{ id: "a1", role: "assistant", content: "First reply", createdAt: stamp }] };
      if (path.split("?")[0] === "/api/amplefile-agent/conversations/second") return { messages: [{ id: "b1", role: "assistant", content: "Second reply", createdAt: stamp }] };
      if (path.endsWith("/runtime")) return { runtime: null };
      if (path.endsWith("/work")) return { work: null };
      if (path.startsWith("/api/agent/composer")) return { composer: null };
      if (path === "/api/connected-folders/outline") return { connectedFolders: [] };
      throw new Error(`Unexpected request: ${path}`);
    };
    const scope = globalThis as unknown as Record<string, unknown>;
    scope.__agentChatApi = { ...realApi, api, createEventSource: () => ({ onmessage: null, onopen: null, onerror: null, lastEventId: "", close() {} }) };
    t.after(async () => { await dom.cleanup(); delete scope.__agentChatApi; });
    const { PopoverApp } = await import("../web-local/src/popover/PopoverApp.js");
    await dom.render(createElement(PopoverApp));
    await dom.waitFor(() => /First reply/.test(dom.container.textContent ?? ""));
    await dom.act(() => (document.querySelector<HTMLButtonElement>('[aria-controls="agent-chat-history"]'))!.click());
    await dom.waitFor(() => [...document.querySelectorAll<HTMLButtonElement>(".agent-chat-row")].some((row) => row.textContent?.includes("Second chat")));
    await dom.act(() => [...document.querySelectorAll<HTMLButtonElement>(".agent-chat-row")].find((row) => row.textContent?.includes("Second chat"))!.click());
    await dom.waitFor(() => /Second reply/.test(dom.container.textContent ?? ""));
    await dom.act(async () => { await new Promise((resolve) => setTimeout(resolve, 50)); });
    assert.equal(dom.container.querySelector(".turn-announcer")?.textContent, "");
  });
}

test("the AmpleFile Agent's streamed words wait for a frame, a reconnect snapshot replaces the reply and steps, and the whole message replaces streamed words", async (t) => {
  const { dom, emit, stream } = await agentHarness(t);
  const reply = () => dom.container.querySelector(".popover-live-reply > .message-body")?.textContent ?? "";
  const progress = () => dom.container.querySelector(".work-step.progress")?.textContent ?? "";
  await emit({ type: "turn_state", running: true, turnId: "turn-1" });
  await emit({ type: "tool", turnId: "turn-1", workTrailId: "tool:stale", toolName: "bash", message: "Running", phase: "running", order: 0 });
  await dom.act(() => {
    for (const text of ["Here", " is"]) stream.onmessage?.({ data: JSON.stringify({ conversationId, type: "assistant_delta", turnId: "turn-1", text, order: 1 }) });
  });
  assert.equal(progress(), "", "streamed words wait for the next frame");
  await dom.settle();
  assert.match(progress(), /Here is/);

  const snapshot: Omit<ChatStreamEvent, "conversationId"> = { type: "turn_snapshot", running: true, turnId: "turn-1", text: "Here is the plan", presentation: {
    text: "Here is the plan", truncated: false,
    workTrail: [{ id: "tool:list", kind: "tool", toolName: "bash", text: "Ran", detail: "amplefile connected-folders list", phase: "complete", order: 0 }],
  } };
  await emit(snapshot);
  await emit(snapshot);
  assert.match(reply(), /Here is the plan/);
  assert.equal(dom.container.querySelectorAll(".work-step.tool").length, 1, "the snapshot's steps replace the old ones, and a replay adds none");
  assert.ok(dom.container.querySelector(".work-step.tool.complete"));

  await emit({ type: "assistant_delta", turnId: "turn-1", text: " for Monday", order: 2 });
  assert.match(reply(), /Here is the plan for Monday/);
  await emit({ type: "assistant_message", turnId: "turn-1", text: "The final plan." });
  assert.match(reply(), /The final plan\./);
  assert.doesNotMatch(reply(), /Monday/);
});

test("the AmpleFile Agent's live reply and steps go once its request is no longer active", async (t) => {
  let latest: unknown = request;
  const { dom, emit } = await agentHarness(t, undefined, () => latest);
  await emit({ type: "turn_state", running: true, turnId: "turn-1" });
  await emit({ type: "tool", turnId: "turn-1", workTrailId: "tool:list", toolName: "bash", message: "Ran", phase: "complete", order: 0 });
  await emit({ type: "assistant_delta", turnId: "turn-1", text: "Partial plan", order: 1 });
  assert.match(dom.container.querySelector(".work-step.progress")?.textContent ?? "", /Partial plan/);
  latest = { ...request, phase: "done", endedAt: new Date().toISOString() };
  await emit({ type: "done", turnId: "turn-1" });
  await dom.waitFor(() => !dom.container.querySelector(".work-step.progress") && !dom.container.querySelector(".work-step.tool"));
});

test("the popover steers the turn it shows and keeps the draft when that turn is gone", async (t) => {
  const { ApiError } = await import("../web-local/src/lib/api.js");
  const requests: unknown[] = [];
  const { dom } = await agentHarness(t, undefined, request, (path, options) => {
    if (path !== "/api/amplefile-agent/messages") return;
    requests.push(options.body);
    throw new ApiError(409, "That turn has ended. Send a new message to continue.", "turn_settled");
  });
  const composer = dom.container.querySelector<HTMLTextAreaElement>(".composer-input textarea")!;
  await dom.act(() => {
    composer.focus();
    Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, "value")!.set!.call(composer, "Start with Wednesday");
    composer.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  await dom.press("Enter");
  await dom.waitFor(() => /That turn has ended/.test(dom.container.textContent ?? ""));
  assert.equal(composer.value, "Start with Wednesday");
  assert.equal(requests.length, 1);
  assert.partialDeepStrictEqual(requests[0], { content: "Start with Wednesday", conversationId, delivery: "steer", turnId: request.taskId });
});

test("sending from the popover clears the last turn's steps and returns to the newest entry", async (t) => {
  // The new request is active once the message is accepted, so the refresh
  // that follows the send keeps whatever the send itself left on screen.
  let latest: unknown = null;
  const posts: unknown[] = [];
  const { dom, emit } = await agentHarness(t, undefined, () => latest, (path, options) => {
    if (path !== "/api/amplefile-agent/messages" || options.method !== "POST") return;
    posts.push(options.body);
    latest = { ...request, taskId: "task-2", content: "Plan next week" };
    return { taskId: "task-2", conversationId };
  });
  const transcript = dom.container.querySelector<HTMLElement>(".popover-transcript")!;
  Object.defineProperties(transcript, { clientHeight: { value: 256 }, scrollHeight: { value: 1200 } });
  transcript.scrollTop = 120;
  await dom.act(() => transcript.dispatchEvent(new Event("scroll")));
  const latestButton = () => [...dom.container.querySelectorAll("button")].find(button => button.textContent === "Latest");
  assert.ok(latestButton());
  await emit({ type: "tool", workTrailId: "tool:left-over", toolName: "read", message: "Read", phase: "complete", order: 0 });
  assert.equal(transcript.scrollTop, 120, "incoming work keeps the reader’s place");
  assert.equal(dom.container.querySelectorAll(".work-step.tool").length, 1);
  const composer = dom.container.querySelector<HTMLTextAreaElement>(".composer-input textarea")!;
  await dom.act(() => {
    Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, "value")!.set!.call(composer, "Plan next week");
    composer.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  await dom.act(async () => { dom.container.querySelector<HTMLButtonElement>('[aria-label="Send Message"]')!.click(); await Promise.resolve(); });
  await dom.waitFor(() => posts.length === 1 && Boolean(dom.container.querySelector(".composer-stop")));
  assert.equal(dom.container.querySelectorAll(".work-step.tool").length, 0, "the last turn's steps are gone");
  await dom.settle();
  assert.ok(transcript.scrollTop + transcript.clientHeight >= transcript.scrollHeight);
  assert.equal(latestButton(), undefined);
});

test("an interrupted reply has one recovery action that leaves the next draft and attachments alone", async t => {
  const detail = "AmpleFile closed before this turn finished. It was not run again because completed tools may already have changed something.";
  const sent: Record<string, unknown>[] = [];
  const { dom } = await agentHarness(t, [{
    id: "interrupted", role: "assistant", turnId: request.taskId, content: detail, createdAt: "2026-10-11T12:01:00Z",
    interruption: { reason: "app_interrupted", message: detail, retryAttempts: 0 },
  }], { ...request, phase: "failed" }, (path, options) => {
    if (path.endsWith("/work")) return { work: {
      taskId: request.taskId, requestId: "request-one", state: "failed", label: "Couldn’t Finish",
      detail: "Work was interrupted when the app closed. Saved work remains; nothing was restarted automatically.",
      canStop: false, canContinue: false, questions: [], questionCount: 0, children: [], result: null,
    } };
    if (path === "/api/amplefile-agent/messages") {
      sent.push(options.body as Record<string, unknown>);
      return { conversationId, taskId: "resumed" };
    }
  });
  const composer = dom.container.querySelector<HTMLTextAreaElement>('[aria-label="Message AmpleFile Agent"]')!;
  await dom.act(() => {
    const paste = new window.Event("paste", { bubbles: true, cancelable: true });
    Object.defineProperty(paste, "clipboardData", { value: { getData: () => "https://example.com/notes" } });
    composer.dispatchEvent(paste);
    Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, "value")!.set!.call(composer, "My next question");
    composer.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  assert.doesNotMatch(dom.container.textContent!, /Couldn’t Finish|nothing was restarted|completed tools may already/);
  const resume = [...dom.container.querySelectorAll("button")].filter(b => b.textContent === "Continue");
  assert.equal(resume.length, 1);
  await dom.act(() => resume[0]!.click());
  assert.equal(sent.length, 1);
  assert.equal(sent[0]!.content, "Continue where you left off.");
  assert.equal(sent[0]!.attachments, undefined);
  assert.equal(composer.value, "My next question");
  assert.ok(dom.container.querySelector('[aria-label="Remove example.com/notes"]'));
});
