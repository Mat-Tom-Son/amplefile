/**
 * A stand-in for the AmpleFile Engine: it knows no thread until one is
 * launched, and plays the frames a test gives it for each turn. Tests that run
 * Chats hand `startFakeEngineChats()`'s `engine` to `startLocalApi({ engine })`
 * or to an `EngineConversationClient`.
 */
import { randomUUID } from "node:crypto";
import { after } from "node:test";
import { join } from "node:path";
import { HarnessChoices } from "../../src/local/engine/harness-choices.js";
import type { EngineRpc } from "../../src/local/engine/engine-rpc.js";
import { startHostToolServer } from "../../src/local/engine/host-tools.js";
import type { EngineChats } from "../../src/local/engine/engine-conversation-client.js";

/** T3 stableCommandId and IdAllocator encode each component at its own level. */
export function delegationIds(key: string = randomUUID(), session: string = randomUUID()) {
  const command = encodeURIComponent(`command:mcp:${encodeURIComponent(session)}:delegate-task:${encodeURIComponent(key)}`);
  return { taskId: "node:delegated-task:" + command, threadId: "thread:delegated-task:" + command,
    messageId: "message:delegated-task:" + command };
}

/** Sends one engine event for the turn. `inRun: false` is for the event that ends the run. */
export type SendFrame = (type: string, payload: any, inRun?: boolean) => void;

/** What a scripted turn knows about itself, beyond its message id. */
export interface ScriptedTurn {
  threadId: string;
  /** The text the harness was sent: the Chat's instructions on a first turn, then the message. */
  text: string;
  /** Calls one of the Chat's AmpleFile tools the way a harness does, and answers with the tool's JSON-RPC reply. */
  callTool(name: string, args?: Record<string, unknown>): Promise<any>;
  /** Engine-to-host admission, before a replayed child starts on its selected harness. */
  reserveChild(taskId: string, threadId: string, harness: string, model: string, title: string): Promise<void>;
  /** The names of the tools this Chat offers. */
  listTools(): Promise<string[]>;
}

/** Plays one turn. It runs just after the engine accepts the message. */
export type TurnScript = (messageId: string, send: SendFrame, turn: ScriptedTurn) => void;

export interface FakeEngineCall { tag: string; payload: any }

type TitleGenerator = (seed: string, selection: { instanceId: string; model: string }) => string;

export function fakeEngine(script: TurnScript, answers: Record<string, unknown> = {}, refuse: (tag: string, payload: any) => void = () => {}, tools?: { url: string; token: string }, title?: string | TitleGenerator) {
  const calls: FakeEngineCall[] = [];
  const projects = new Map<string, string>();
  const threads = new Set<string>();
  const receipts = new Map<string, { rejected?: string }>();
  const settings = { ...(answers["server.getSettings"] as Record<string, unknown> ?? {}) };
  const titleInputs = new Map<string, { seed: string; modelSelection: { instanceId: string; model: string } }>();
  const subscribers = new Map<string, Set<(frame: unknown) => void>>();
  const projections = new Map<string, Record<string, any[]>>();
  const events = new Map<string, any[]>();
  const fileChanges = new Map<string, any>();
  const stopRun = new Map<string, (background: boolean) => void>();
  const titles = new Map<string, string>();
  const emit = (threadId: string, frame: any) => {
    if (frame.kind === "event") {
      const log = events.get(threadId) ?? [];
      frame = structuredClone({ sequence: log.length + 1, ...frame });
      log.push(frame);
      events.set(threadId, log);
      if (frame.event.type === "thread.metadata-updated") titles.set(threadId, frame.event.payload.title);
    }
    for (const listener of subscribers.get(threadId) ?? []) listener(frame);
  };
  const ask = async (threadId: string, body: unknown) => {
    if (!tools) throw new Error("This fake engine was given no tool server.");
    return (await fetch(tools.url, {
      method: "POST",
      headers: { "content-type": "application/json", authorization: `Bearer ${tools.token}`, "x-amplefile-thread": threadId },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, ...(body as object) }),
    })).json() as Promise<any>;
  };
  const begin = (threadId: string, messageId: string, text: string, selection: any) => {
    const runId = `run-${messageId}`;
    const projection = projections.get(threadId) ?? { runs: [], nodes: [], runtimeRequests: [], providerTurns: [], providerThreads: [], providerSessions: [], turnItems: [], subagents: [] };
    projections.set(threadId, projection);
    const nodeId = `node-${messageId}`;
    const providerThreadId = `provider-${threadId}`;
    const run = { id: runId, userMessageId: messageId, rootNodeId: nodeId, providerThreadId, providerInstanceId: selection.instanceId, modelSelection: selection, status: "running" };
    projection.runs!.push(run);
    projection.nodes!.push({ id: nodeId, runId });
    projection.turnItems!.push({ id: messageId, type: "user_message", messageId, runId, nodeId, text, ordinal: projection.turnItems!.length });
    let nextCall = 0;
    const send: SendFrame = (type, payload, inRun = true) => {
      if (run.status === "interrupted" && type === "run.updated" && payload.status !== "interrupted") return;
      const tables: Record<string, string> = { "run.updated": "runs", "node.updated": "nodes", "runtime-request.updated": "runtimeRequests",
        "provider-turn.updated": "providerTurns", "provider-thread.updated": "providerThreads", "provider-session.updated": "providerSessions",
        "turn-item.updated": "turnItems", "subagent.updated": "subagents" };
      const defaults: Record<string, object> = {
        "run.updated": run,
        "runtime-request.updated": { nodeId, responseCapability: { type: "live", providerSessionId: "session" } },
        "provider-turn.updated": { id: `provider-turn-${messageId}`, nodeId, providerThreadId, ordinal: 1, status: "completed" },
        "provider-thread.updated": { id: providerThreadId, providerSessionId: "session", pendingBackgroundTasks: [] },
        "node.updated": { runId },
        "subagent.updated": { runId, parentNodeId: nodeId },
        "turn-item.updated": { runId, nodeId, updatedAt: new Date().toISOString() },
      };
      payload = { ...defaults[type], ...payload };
      const records = projection[tables[type]!]!;
      if (records) {
        const existing = records.find(row => row.id === payload.id && (type !== "turn-item.updated" || row.runId === runId));
        if (type === "turn-item.updated") payload.ordinal ??= existing?.ordinal ?? records.length;
        if (type === "turn-item.updated" && payload.type === "file_change") {
          fileChanges.set(`${threadId}/${payload.id}`, structuredClone(payload));
          const { diffStr, oldStr, newStr, ...wire } = payload;
          payload = payload.status === "failed" && diffStr ? { ...wire, diffStr } : wire;
        }
        if (existing && type === "turn-item.updated") records[records.indexOf(existing)] = payload;
        else if (existing) Object.assign(existing, payload);
        else records.push(payload);
      }
      emit(threadId, { kind: "event", event: { type, payload, ...(inRun ? { runId } : {}) } });
    };
    stopRun.set(runId, background => {
      if (run.status === "running") send("run.updated", { status: "interrupted" });
      for (const row of projection.providerTurns!) {
        if (row.nodeId === nodeId && ["running", "pending"].includes(row.status)) send("provider-turn.updated", { ...row, status: "interrupted" });
      }
      if (!background) return;
      send("provider-thread.updated", { pendingBackgroundTasks: [] });
      for (const row of projection.subagents!) {
        if (row.runId === runId && ["pending", "running", "waiting"].includes(row.status)) send("subagent.updated", { ...row, status: "interrupted" });
      }
      for (const row of projection.turnItems!) {
        if (row.runId === runId && ["pending", "running", "waiting"].includes(row.status)) send("turn-item.updated", { ...row, status: "interrupted" });
      }
    });
    // A fast reply may complete before dispatch returns. Later events go only to current subscribers.
    script(messageId, send, {
      threadId, text,
      async reserveChild(taskId, childThreadId, harness, model, title) {
        const reply = await ask(threadId, { method: "delegation/reserve", params: { parentMessageId: messageId,
          taskId, parentThreadId: threadId, threadId: childThreadId, harness, model, title, assignment: title } });
        if (!reply.result?.recorded) throw new Error(reply.error?.message ?? "Child admission failed.");
      },
      callTool: (name, args = {}) => ask(threadId, { method: "tools/call", params: { name, arguments: { amplefileCall: messageId.slice(0, -6) + String(++nextCall).padStart(6, "0"), ...args } } }),
      listTools: async () => (await ask(threadId, { method: "tools/list" })).result.tools.map((tool: { name: string }) => tool.name),
    });
  };
  const dispatch = (tag: string, payload: any) => {
    if (tag === "server.getConfig" || tag === "server.refreshProviders") {
      return answers[tag] ?? { providers: [{ instanceId: "codex", installed: true, status: "ready",
        models: [{ slug: "some-model" }], slashCommands: [{ name: "compact" }] }] };
    }
    if (tag === "orchestration.getThreadProjection" && projections.has(payload.threadId)) {
      return structuredClone({ thread: { id: payload.threadId }, ...projections.get(payload.threadId) });
    }
    if (tag === "server.getSettings") return { ...settings };
    if (tag === "server.updateSettings") Object.assign(settings, payload.patch);
    // A harness told to stop ends its run as interrupted.
    if (tag === "orchestration.dispatchCommand" && (payload.type === "run.interrupt" || payload.type === "thread.stop")) {
      const runId = payload.runId ?? projections.get(payload.threadId)?.runs!.at(-1)?.id;
      const stop = stopRun.get(runId);
      if (!stop) throw new Error("No such run.");
      setTimeout(() => stop(payload.type === "thread.stop"), 30);
    }
    if (tag === "projects.mutate" && payload.type === "project.create") {
      if (projects.has(payload.projectId)) throw new Error("Project already exists and cannot be created twice.");
      projects.set(payload.projectId, payload.workspaceRoot);
    }
    if (tag === "orchestration.launchThread") {
      if (!projects.has(payload.projectId)) throw new Error("The thread needs a committed project.");
      if (threads.has(payload.threadId)) throw new Error("The thread already exists.");
      threads.add(payload.threadId);
      if (payload.generateTitle) titleInputs.set(payload.threadId, { seed: payload.title, modelSelection: payload.modelSelection });
      begin(payload.threadId, payload.initialMessage.messageId, payload.initialMessage.text, payload.modelSelection);
    }
    if (tag === "orchestration.dispatchCommand" && payload.type === "message.dispatch") {
      if (!threads.has(payload.threadId)) throw new Error(`No orchestration projection exists for thread ${payload.threadId}.`);
      if (payload.dispatchMode.type === "steer_active") {
        const target = projections.get(payload.threadId)?.runs!.find(run => run.id === payload.dispatchMode.targetRunId && run.status === "running");
        if (!target || /^\/[\w:-]+(?:\s|$)/u.test(payload.text.trim())) {
          throw new Error("This message cannot steer the running turn. Send it as a new message.");
        }
      }
      if (payload.dispatchMode.type === "start_immediately") begin(payload.threadId, payload.messageId, payload.text, payload.modelSelection);
    }
    if (tag === "orchestration.dispatchCommand" && payload.type === "thread.fork") {
      if (!threads.has(payload.sourceThreadId)) throw new Error(`No orchestration projection exists for thread ${payload.sourceThreadId}.`);
      if (!projections.get(payload.sourceThreadId)?.runs!.some(run => run.id === payload.sourcePoint.runId && run.status === "completed")) throw new Error("No such completed run.");
      threads.add(payload.targetThreadId);
    }
    if (tag === "orchestration.getThreadTitles") {
      return Object.fromEntries(payload.threadIds.flatMap((id: string) => {
        const input = titleInputs.get(id);
        const generated = titles.get(id) ?? (typeof title === "function" ? input && title(input.seed, input.modelSelection) : title);
        return threads.has(id) ? [[id, generated ?? input?.seed ?? id]] : [];
      }));
    }
    if (tag === "orchestration.dispatchCommand" && payload.type === "runtime-request.respond") {
      const projection = projections.get(payload.threadId) ?? answers["orchestration.getThreadProjection"] as { runtimeRequests?: any[] } | undefined;
      const request = projection?.runtimeRequests?.find(row => row.id === payload.requestId);
      if (!request || request.status !== "pending") throw new Error("Runtime request is resolved.");
      if (request.responseCapability.type === "not_resumable") throw new Error(request.responseCapability.reason);
      if (request.kind === "user_input" && request.responseCapability.type === "live" && !payload.answers) throw new Error("User input requires answers.");
      Object.assign(request, { status: "resolved", decision: payload.decision, answers: payload.answers });
      emit(payload.threadId, { kind: "event", event: { type: "runtime-request.updated", payload: request } });
    }
    if (tag === "orchestration.getTurnItem" && answers[tag]) return answers[tag];
    if (tag === "orchestration.getTurnItem") return { item: fileChanges.get(`${payload.threadId}/${payload.itemId}`) ?? null };
    return answers[tag] ?? {};
  };
  const rpc = {
    async call(tag: string, payload: any) {
      calls.push({ tag, payload });
      refuse(tag, payload);
      if (!payload?.commandId) return dispatch(tag, payload);
      const prior = receipts.get(payload.commandId);
      if (prior?.rejected) throw new Error(prior.rejected);
      if (prior) return {};
      try {
        if (payload.receiptOnly) throw new Error("The turn was stopped before the engine accepted it.");
        const result = dispatch(tag, payload);
        receipts.set(payload.commandId, {});
        return result;
      } catch (error) {
        receipts.set(payload.commandId, { rejected: String(error) });
        throw error;
      }
    },
    stream(_tag: string, payload: any, onValue: (frame: unknown) => void) {
      const listeners = subscribers.get(payload.threadId) ?? new Set();
      subscribers.set(payload.threadId, listeners);
      listeners.add(onValue);
      const log = events.get(payload.threadId) ?? [];
      if (payload.afterSequence === undefined) {
        onValue(structuredClone({ kind: "snapshot", snapshotSequence: log.length, hasMoreHistory: false, historyCursor: null,
          projection: projections.get(payload.threadId) }));
      } else {
        for (const event of log.slice(payload.afterSequence)) onValue(event);
      }
      if (payload.requestCompletionMarker) onValue({ kind: "synchronized" });
      const closed = Promise.withResolvers<void>();
      return { done: closed.promise, cancel() { listeners.delete(onValue); closed.resolve(); } };
    },
    async projects() {
      calls.push({ tag: "GET /api/projects", payload: {} });
      return [...projects].map(([id, workspaceRoot]) => ({ id, workspaceRoot }));
    },
    async historyPage() { throw new Error("The fake snapshot has no older history."); },
    async uploadPicture(name: string, mimeType: string, bytes: Buffer) {
      const result = { type: "image", id: "stored-1", name, mimeType, sizeBytes: bytes.length };
      calls.push({ tag: "pictureUpload", payload: { ...result, bytes } });
      return result;
    },
    close() {},
  };
  return { rpc: rpc as unknown as EngineChats["rpc"], calls, emit };
}

/** A turn that says one thing and ends. */
export const reply = (text: string): TurnScript => (_messageId, send) => {
  send("turn-item.updated", { id: "m1", type: "assistant_message", text, streaming: false });
  send("provider-turn.updated", { turnTokenUsage: { usageScope: "main_agent", usageStatus: "complete", hasSubagents: false, inputTokens: 12, outputTokens: 3 } });
  send("run.updated", { status: "completed" }, false);
};

/** A turn that takes `ms`, then says one thing and ends. A turn told to stop meanwhile says nothing more. */
export const hold = (ms: number, text = "Command completed."): TurnScript => (messageId, send, turn) => {
  setTimeout(() => reply(text)(messageId, send, turn), ms);
};

/** A run the harness fails, saying why. */
export const fail = (message: string): TurnScript => (_messageId, send) => {
  send("turn-item.updated", { id: "provider-error", type: "error", status: "failed", failure: { class: "provider_error", message, code: null, retryable: null } });
  send("run.updated", { status: "failed" }, false);
};

/** A message that begins `/hold` takes `ms` and ends well; any other is a run the harness fails, as one with no working model does. */
export const holdOrFail = (ms: number, message = "The model is overloaded."): TurnScript => (messageId, send, turn) =>
  (/(^|\n)\/hold\b/.test(turn.text) ? hold(ms) : fail(message))(messageId, send, turn);

/**
 * The engine side of a running app: a fake engine, a real tool server, and one
 * harness and model for every Chat. `script` may be replaced between turns
 * through `play`. Every new Chat is titled `title` at once; with `title: null`
 * the engine writes none. Naming can still be pending when the next turn starts.
 */
export async function startFakeEngineChats(script: TurnScript = reply("Done."), options: { answers?: Record<string, unknown>; refuse?: (tag: string, payload: any) => void; harness?: { id: string; model: string }; title?: string | null } = {}) {
  const tools = await startHostToolServer();
  // A test that forgets to close leaves no listening server to keep its file running.
  after(() => tools.close().catch(() => undefined));
  let current = script;
  const { rpc, calls, emit } = fakeEngine((messageId, send, turn) => current(messageId, send, turn), options.answers, options.refuse, tools, options.title === null ? undefined : options.title ?? "A Titled Chat");
  const engine: EngineChats = { rpc, tools, harness: options.harness ?? { id: "codex", model: "some-model" } };
  return {
    engine,
    calls,
    emit,
    /** The turns from now on play this script. */
    play(next: TurnScript) { current = next; },
    /** The text each turn sent the harness, in order. */
    sent: () => {
      // A retried dispatch with the same message id is one turn.
      const turns = new Map<string, string>();
      for (const call of calls) {
        if (call.tag !== "orchestration.launchThread" && call.payload?.type !== "message.dispatch") continue;
        turns.set(call.payload.initialMessage?.messageId ?? call.payload.messageId, call.payload.initialMessage?.text ?? call.payload.text);
      }
      return [...turns.values()];
    },
    close: () => tools.close(),
  };
}

/** An engine with one ready harness (Codex, model "model") and no Chats: what the AI settings routes need before they answer. */
export function settingsEngine(root: string, models = [{ slug: "model", name: "Model" }]): EngineChats {
  const providers = [{ instanceId: "codex", installed: true, status: "ready", version: "1.0.0", auth: { status: "authenticated" }, models: models.map(model => ({ ...model, capabilities: null })) }];
  const rpc = { async call(tag: string) { return tag === "server.getConfig" || tag === "server.refreshProviders" ? { providers } : {}; } } as unknown as EngineRpc;
  return { rpc, tools: {} as never, choices: new HarnessChoices(rpc, join(root, "engine", "harness-choices.json")) };
}
