/**
 * A stand-in for the AmpleFile Engine: it knows no thread until one is
 * launched, and plays the frames a test gives it for each turn. Tests that run
 * Chats hand `startFakeEngineChats()`'s `engine` to `startLocalApi({ engine })`
 * or to an `EngineConversationClient`.
 */
import { after } from "node:test";
import { join } from "node:path";
import { HarnessChoices } from "../../src/local/engine/harness-choices.js";
import type { EngineRpc } from "../../src/local/engine/engine-rpc.js";
import { startHostToolServer } from "../../src/local/engine/host-tools.js";
import type { EngineChats } from "../../src/local/engine/engine-conversation-client.js";

/** Sends one engine event for the turn. `inRun: false` is for the event that ends the run. */
export type SendFrame = (type: string, payload: any, inRun?: boolean) => void;

/** What a scripted turn knows about itself, beyond its message id. */
export interface ScriptedTurn {
  threadId: string;
  /** The text the harness was sent: the Chat's instructions on a first turn, then the message. */
  text: string;
  /** Calls one of the Chat's AmpleFile tools the way a harness does, and answers with the tool's JSON-RPC reply. */
  callTool(name: string, args?: Record<string, unknown>): Promise<any>;
  /** The names of the tools this Chat offers. */
  listTools(): Promise<string[]>;
}

/** Plays one turn. It runs just after the engine accepts the message. */
export type TurnScript = (messageId: string, send: SendFrame, turn: ScriptedTurn) => void;

export interface FakeEngineCall { tag: string; payload: any }

type TitleGenerator = (seed: string, selection: { instanceId: string; model: string }) => string;

export function fakeEngine(script: TurnScript, answers: Record<string, unknown> = {}, refuse: (tag: string, payload: any) => void = () => {}, tools?: { url: string; token: string }, title?: string | TitleGenerator) {
  const calls: FakeEngineCall[] = [];
  const threads = new Set<string>();
  const receipts = new Map<string, { rejected?: string }>();
  const settings = { ...(answers["server.getSettings"] as Record<string, unknown> ?? {}) };
  const titleInputs = new Map<string, { seed: string; modelSelection: { instanceId: string; model: string } }>();
  const subscribers = new Map<string, Set<(frame: unknown) => void>>();
  const projections = new Map<string, { runs: any[]; nodes: any[]; runtimeRequests: any[]; providerTurns: any[]; turnItems: any[] }>();
  const emit = (threadId: string, frame: unknown) => {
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
  const begin = (threadId: string, messageId: string, text: string) => {
    const runId = `run-${messageId}`;
    const projection = projections.get(threadId) ?? { runs: [], nodes: [], runtimeRequests: [], providerTurns: [], turnItems: [] };
    projections.set(threadId, projection);
    const run = { id: runId, userMessageId: messageId, status: "running" };
    projection.runs.push(run);
    const nodeId = `node-${messageId}`;
    projection.nodes.push({ id: nodeId, runId });
    let nextCall = 0;
    const send: SendFrame = (type, payload, inRun = true) => {
      if (run.status !== "running") return;
      if (type === "run.updated") Object.assign(run, payload);
      if (type === "runtime-request.updated") {
        payload = { nodeId, ...payload };
        projection.runtimeRequests.push(payload);
      }
      if (type === "provider-turn.updated") projection.providerTurns.push({ nodeId, ...payload });
      if (type === "turn-item.updated") {
        const existing = projection.turnItems.find(entry => entry.id === payload.id && entry.runId === runId);
        payload = { ordinal: existing?.ordinal ?? projection.turnItems.length, ...payload };
        if (existing) Object.assign(existing, payload);
        else projection.turnItems.push({ runId, ...payload });
      }
      emit(threadId, { kind: "event", event: { type, payload: type === "run.updated" ? { ...run } : payload, ...(inRun ? { runId } : {}) } });
    };
    // A fast reply may complete before dispatch returns. Later events go only to current subscribers.
    script(messageId, send, {
      threadId, text,
      callTool: (name, args = {}) => ask(threadId, { method: "tools/call", params: { name, arguments: { amplefileCall: messageId.slice(0, -6) + String(++nextCall).padStart(6, "0"), ...args } } }),
      listTools: async () => (await ask(threadId, { method: "tools/list" })).result.tools.map((tool: { name: string }) => tool.name),
    });
  };
  const dispatch = (tag: string, payload: any) => {
    if (tag === "server.getSettings") return { ...settings };
    if (tag === "server.updateSettings") Object.assign(settings, payload.patch);
    // A harness told to stop ends its run as interrupted.
    if (tag === "orchestration.dispatchCommand" && payload.type === "run.interrupt") {
      const run = projections.get(payload.threadId)?.runs.find(entry => entry.id === payload.runId);
      if (!run) throw new Error("No such run.");
      setTimeout(() => {
        run.status = "interrupted";
        emit(payload.threadId, { kind: "event", event: { type: "run.updated", payload: run } });
      }, 30);
    }
    if (tag === "orchestration.launchThread") {
      threads.add(payload.threadId);
      if (payload.generateTitle) titleInputs.set(payload.threadId, { seed: payload.title, modelSelection: payload.modelSelection });
      begin(payload.threadId, payload.initialMessage.messageId, payload.initialMessage.text);
    }
    if (tag === "orchestration.dispatchCommand" && payload.type === "message.dispatch") {
      if (!threads.has(payload.threadId)) throw new Error(`No orchestration projection exists for thread ${payload.threadId}.`);
      if (payload.dispatchMode.type === "steer_active") {
        const target = projections.get(payload.threadId)?.runs.find(run => run.id === payload.dispatchMode.targetRunId && run.status === "running");
        if (!target || /^\/[\w:-]+(?:\s|$)/u.test(payload.text.trim())) {
          throw new Error("This message cannot steer the running turn. Send it as a new message.");
        }
      }
      if (payload.dispatchMode.type === "start_immediately") begin(payload.threadId, payload.messageId, payload.text);
    }
    if (tag === "orchestration.dispatchCommand" && payload.type === "thread.fork") {
      if (!threads.has(payload.sourceThreadId)) throw new Error(`No orchestration projection exists for thread ${payload.sourceThreadId}.`);
      if (!projections.get(payload.sourceThreadId)?.runs.some(run => run.id === payload.sourcePoint.runId && run.status === "completed")) throw new Error("No such completed run.");
      threads.add(payload.targetThreadId);
    }
    if (tag === "orchestration.getTurnItem" && answers[tag]) return answers[tag];
    if (tag === "orchestration.getTurnItem") return { item: { id: payload.itemId, type: "file_change", status: "completed", changes: [{ path: "notes.txt", operation: "update" }], diffStr: "-red\n+blue" } };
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
      // With a title to give, a thread already has it when it is asked about, as a real engine's does soon after its first message.
      const input = titleInputs.get(payload.threadId);
      const generated = typeof title === "function" ? (input && title(input.seed, input.modelSelection)) : title;
      onValue({ kind: "snapshot", projection: { ...projections.get(payload.threadId), ...(generated ? { thread: { title: generated } } : {}) } });
      return { done: new Promise(() => {}), cancel() { listeners.delete(onValue); } };
    },
    close() {},
  };
  return { rpc: rpc as unknown as EngineChats["rpc"], calls, emit };
}

/** A turn that says one thing and ends. */
export const reply = (text: string): TurnScript => (_messageId, send) => {
  send("turn-item.updated", { id: "m1", type: "assistant_message", text, streaming: false });
  send("provider-turn.updated", { turnTokenUsage: { inputTokens: 12, outputTokens: 3 } });
  send("run.updated", { status: "completed" }, false);
};

/** A turn that takes `ms`, then says one thing and ends. A turn told to stop meanwhile says nothing more. */
export const hold = (ms: number, text = "Command completed."): TurnScript => (messageId, send, turn) => {
  setTimeout(() => reply(text)(messageId, send, turn), ms);
};

/** A run the harness fails, saying why. */
export const fail = (message: string): TurnScript => (_messageId, send) => {
  send("run.updated", { status: "failed", failure: { message } }, false);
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
      // A Chat's first message is tried as a message, refused, then sent as the start of its thread: one turn.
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
  const rpc = { async call(tag: string) { return tag === "server.getConfig" ? { providers } : {}; } } as unknown as EngineRpc;
  return { rpc, tools: {} as never, choices: new HarnessChoices(rpc, join(root, "engine", "harness-choices.json")) };
}
