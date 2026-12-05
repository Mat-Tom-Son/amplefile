import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { isPiTurnCancelledError, isPiTurnNotRunningError, PiTurnFailure, type PiChatEvent } from "../src/local/agent/pi-client.js";
import { copyEngineConversation, EngineConversationClient, engineThreadId, type EngineChats, type EngineConversationClientOptions } from "../src/local/engine/engine-conversation-client.js";
import { startHostToolServer } from "../src/local/engine/host-tools.js";

/** An engine that knows no thread until one is launched, and plays the frames a test gives it for each turn. */
function fakeEngine(script: (messageId: string, send: (type: string, payload: any, inRun?: boolean) => void) => void, answers: Record<string, unknown> = {}, refuse: (tag: string, payload: any) => void = () => {}) {
  const calls: Array<{ tag: string; payload: any }> = [];
  const threads = new Set<string>();
  const subscribers = new Map<string, (frame: unknown) => void>();
  const begin = (threadId: string, messageId: string) => {
    const runId = `run-${messageId}`;
    // The subscription opens after the message is accepted.
    setTimeout(() => {
      const emit = subscribers.get(threadId)!;
      emit({ kind: "event", event: { type: "run.updated", payload: { id: runId, userMessageId: messageId, status: "running" } } });
      script(messageId, (type, payload, inRun = true) => emit({ kind: "event", event: { type, payload: type === "run.updated" ? { id: runId, ...payload } : payload, ...(inRun ? { runId } : {}) } }));
    }, 5);
  };
  const rpc = {
    async call(tag: string, payload: any) {
      calls.push({ tag, payload });
      refuse(tag, payload);
      // A harness told to stop ends its run as interrupted.
      if (tag === "orchestration.dispatchCommand" && payload.type === "run.interrupt") {
        setTimeout(() => subscribers.get(payload.threadId)?.({ kind: "event", event: { type: "run.updated", payload: { id: payload.runId, status: "interrupted" } } }), 30);
      }
      if (tag === "orchestration.launchThread") { threads.add(payload.threadId); begin(payload.threadId, payload.initialMessage.messageId); }
      if (tag === "orchestration.dispatchCommand" && payload.type === "message.dispatch") {
        if (!threads.has(payload.threadId)) throw new Error(`No orchestration projection exists for thread ${payload.threadId}.`);
        if (payload.dispatchMode.type === "start_immediately") begin(payload.threadId, payload.messageId);
      }
      if (tag === "orchestration.dispatchCommand" && payload.type === "thread.fork") {
        if (!threads.has(payload.sourceThreadId)) throw new Error("No such thread.");
        threads.add(payload.targetThreadId);
      }
      if (tag === "orchestration.getTurnItem") return { item: { id: payload.itemId, type: "file_change", status: "completed", changes: [{ path: "notes.txt", operation: "update" }], diffStr: "-red\n+blue" } };
      return answers[tag] ?? {};
    },
    stream(_tag: string, payload: any, onValue: (frame: unknown) => void) {
      subscribers.set(payload.threadId, onValue);
      onValue({ kind: "snapshot", projection: { runs: [] } });
      return { done: new Promise(() => {}), cancel() {} };
    },
    close() {},
  };
  return { rpc: rpc as unknown as EngineChats["rpc"], calls, emit: (threadId: string, frame: unknown) => subscribers.get(threadId)?.(frame) };
}

async function withChat<Result>(script: Parameters<typeof fakeEngine>[0], body: (chat: { client: EngineConversationClient; events: PiChatEvent[]; calls: Array<{ tag: string; payload: any }>; engine: EngineChats; folder: string; checklists: any[]; emit: (frame: unknown) => void }) => Promise<Result>, extra: { answers?: Record<string, unknown>; options?: EngineConversationClientOptions; refuse?: (tag: string, payload: any) => void } = {}) {
  const folder = await mkdtemp(join(tmpdir(), "amplefile-engine-chat-"));
  const tools = await startHostToolServer();
  const { rpc, calls, emit } = fakeEngine(script, extra.answers, extra.refuse);
  const engine: EngineChats = { rpc, tools, harness: { id: "codex", model: "some-model" } };
  const checklists: any[] = [];
  const client = new EngineConversationClient("chat-1", folder, engine, {
    workerInstructions: async () => "Write in British English.",
    checklist: { set: async input => { checklists.push(input); return { items: input.items } as any; } },
    ...extra.options,
  });
  const events: PiChatEvent[] = [];
  client.on("event", event => events.push(event));
  try {
    return await body({ client, events, calls, engine, folder, checklists, emit: frame => emit(engineThreadId(folder, "chat-1"), frame) });
  } finally {
    await client.stop();
    await tools.close();
    await rm(folder, { recursive: true, force: true });
  }
}

const reply = (text: string): Parameters<typeof fakeEngine>[0] => (_messageId, send) => {
  send("turn-item.updated", { id: "m1", type: "assistant_message", text, streaming: false });
  send("provider-turn.updated", { turnTokenUsage: { inputTokens: 12, outputTokens: 3 } });
  send("run.updated", { status: "completed" }, false);
};
const turn = (taskId: string) => ({ connectedFolderTurn: { taskId } as any });
const sentText = (call: { payload: any }) => call.payload.initialMessage?.text ?? call.payload.text;

test("a Chat's first turn starts its session with the Chat's instructions, and later turns send only the message", async () => {
  await withChat(reply("Done."), async ({ client, events, calls, folder }) => {
    assert.equal(await client.prompt("Tidy the notes.", turn("task-1")), "Done.");
    const launch = calls.find(call => call.tag === "orchestration.launchThread")!;
    assert.equal(launch.payload.threadId, engineThreadId(folder, "chat-1"));
    assert.deepEqual(launch.payload.modelSelection, { instanceId: "codex", model: "some-model" });
    assert.match(sentText(launch), /<amplefile_instructions>[\s\S]*Connected Folder's Worker in AmpleFile[\s\S]*Write in British English\.[\s\S]*<\/amplefile_instructions>[\s\S]*Tidy the notes\.$/);
    assert.doesNotMatch(sentText(launch), /pi agent harness/);

    assert.deepEqual(events.map(event => [event.type, event.turnId]), [["assistant_delta", "task-1"], ["assistant_message", "task-1"], ["assistant_message", "task-1"]]);
    assert.deepEqual(client.getTurnUsage(), { provider: "codex", modelId: "some-model", inputTokens: 12, outputTokens: 3 });
    assert.equal(client.getTurnPresentation()?.segments.at(-1)?.kind, "final");

    await client.prompt("And the list.", turn("task-2"));
    assert.doesNotMatch(sentText(calls.filter(call => call.payload.type === "message.dispatch").at(-1)!), /amplefile_instructions/);
  });
});

test("after the harness compacts the session, the next turn carries the instructions again", async () => {
  await withChat((_messageId, send) => {
    send("turn-item.updated", { id: "k1", type: "compaction", status: "completed" });
    send("turn-item.updated", { id: "m1", type: "assistant_message", text: "Ok.", streaming: false });
    send("run.updated", { status: "completed" }, false);
  }, async ({ client, calls }) => {
    await client.prompt("One.", turn("task-1"));
    await client.prompt("Two.", turn("task-2"));
    assert.match(sentText(calls.filter(call => call.payload.type === "message.dispatch").at(-1)!), /<amplefile_instructions>/);
  });
});

test("an AmpleFile tool called by the harness runs as the Chat's running turn, and refuses between turns", async () => {
  let callTool: () => Promise<any> = async () => undefined;
  await withChat((_messageId, send) => {
    void callTool().then(() => {
      send("turn-item.updated", { id: "m1", type: "assistant_message", text: "Listed.", streaming: false });
      send("run.updated", { status: "completed" }, false);
    });
  }, async ({ client, engine, folder, checklists }) => {
    callTool = async () => (await fetch(engine.tools.url, {
      method: "POST",
      headers: { "content-type": "application/json", authorization: `Bearer ${engine.tools.token}`, "x-amplefile-thread": engineThreadId(folder, "chat-1") },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "checklist", arguments: { items: [{ text: "Tidy", status: "pending" }] } } }),
    })).json();
    await client.prompt("Make a list.", turn("task-7"));
    assert.equal(checklists.at(-1)?.taskId, "task-7");
    assert.equal((await callTool()).result.isError, true, "no turn is running now");
  });
});

test("Computer Control's tools are offered with the Chat's own, a takeover stops the turn, and closing the Chat ends its use of them", async () => {
  const asked: Array<{ cwd: string }> = [];
  let takeOver = () => {};
  let closed = 0;
  let listTools: () => Promise<any> = async () => undefined;
  let listed: string[] = [];
  await withChat((_messageId, send) => {
    void listTools().then(answer => {
      listed = answer.result.tools.map((tool: { name: string }) => tool.name);
      takeOver();
      send("run.updated", { status: "interrupted" }, false);
    });
  }, async ({ client, engine, folder }) => {
    listTools = async () => (await fetch(engine.tools.url, {
      method: "POST",
      headers: { "content-type": "application/json", authorization: `Bearer ${engine.tools.token}`, "x-amplefile-thread": engineThreadId(folder, "chat-1") },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/list" }),
    })).json();
    await assert.rejects(client.prompt("Open the calculator."), isPiTurnCancelledError);
    assert.deepEqual(asked, [{ cwd: folder }]);
    assert.ok(listed.includes("checklist") && listed.includes("find_roots"), listed.join(", "));
    assert.ok((await client.getState()).activeTools.includes("find_roots"));
    await client.stop();
    assert.equal(closed, 1);
  }, { options: { computer: {
    status: () => ({ state: "unknown", detail: "", checkedAt: "" }),
    setup: async () => ({ state: "unknown", detail: "", checkedAt: "" }),
    async tools(chat) {
      asked.push({ cwd: chat.cwd });
      takeOver = () => chat.stop?.();
      return { tools: [{ name: "find_roots", label: "Find", description: "Lists windows.", parameters: { type: "object", properties: {} }, execute: async () => ({ content: [], details: {} }) } as any], close: async () => { closed += 1; } };
    },
    shutdown: async () => {},
  } } });
});

test("a Mac whose computer helper cannot load still chats, without the computer's tools", async () => {
  await withChat(reply("Hello."), async ({ client }) => {
    assert.equal(await client.prompt("Hi."), "Hello.");
    assert.ok(!(await client.getState()).activeTools.includes("find_roots"));
  }, { options: { computer: {
    status: () => ({ state: "unknown", detail: "", checkedAt: "" }),
    setup: async () => ({ state: "unknown", detail: "", checkedAt: "" }),
    tools: async () => { throw new Error("The helper is missing."); },
    shutdown: async () => {},
  } } });
});

test("a finished file change is shown with its diff and reported as a file the turn wrote", async () => {
  await withChat((_messageId, send) => {
    send("turn-item.updated", { id: "f1", type: "file_change", status: "completed", fileName: "notes.txt" });
    send("turn-item.updated", { id: "m1", type: "assistant_message", text: "Changed.", streaming: false });
    send("run.updated", { status: "completed" }, false);
  }, async ({ client, events, folder }) => {
    const written: unknown[] = [];
    client.on("file-tool-wrote", write => written.push(write));
    await client.prompt("Change it.", turn("task-1"));
    assert.deepEqual(events.find(event => event.type === "tool")?.edit, { path: "notes.txt", diff: "-red\n+blue", truncated: false });
    assert.deepEqual(written, [{ path: join(folder, "notes.txt"), taskId: "task-1" }]);
    assert.deepEqual(client.getTurnWorkTrail().map(row => [row.toolName, row.phase]), [["edit", "complete"]]);
  });
});

test("a run the harness fails is a turn failure that keeps what was written so far", async () => {
  await withChat((_messageId, send) => {
    send("turn-item.updated", { id: "m1", type: "assistant_message", text: "Half an ans", streaming: true });
    send("run.updated", { status: "failed", failure: { message: "The model is overloaded." } }, false);
  }, async ({ client }) => {
    await assert.rejects(client.prompt("Go.", turn("task-1")), (error: unknown) =>
      error instanceof PiTurnFailure && error.message === "The model is overloaded." && error.partialText === "Half an ans" && error.provider === "codex");
  });
});

test("Stop shows nothing more at once, tells the engine to interrupt the run, and ends the turn once the harness has stopped", async () => {
  await withChat((_messageId, send) => {
    send("turn-item.updated", { id: "m1", type: "assistant_message", text: "Working", streaming: true });
    setTimeout(() => send("turn-item.updated", { id: "m1", type: "assistant_message", text: "Working on", streaming: true }), 60);
  }, async ({ client, events, calls }) => {
    const running = client.prompt("Go.", turn("task-1"));
    let ended = false;
    running.catch(() => { ended = true; });
    await new Promise(resolve => setTimeout(resolve, 40));
    assert.equal(await client.abort(), true);
    await new Promise(resolve => setTimeout(resolve, 5));
    assert.equal(ended, false, "the turn is not over while the harness may still be working");
    await assert.rejects(running, isPiTurnCancelledError);
    assert.ok(calls.some(call => call.payload.type === "run.interrupt"));
    await new Promise(resolve => setTimeout(resolve, 80));
    assert.equal(events.filter(event => event.type === "assistant_delta").length, 1);
    assert.equal(await client.abort(), false, "nothing is running any more");
  });
});

test("Stop while the message is still being put together sends the harness nothing", async () => {
  await withChat(reply("Done."), async ({ client, calls }) => {
    const running = client.prompt("Go.", { ...turn("task-1"), loadContextAttachments: async () => { await new Promise(resolve => setTimeout(resolve, 60)); return []; } });
    await new Promise(resolve => setTimeout(resolve, 10));
    assert.equal(await client.abort(), true);
    await assert.rejects(running, isPiTurnCancelledError);
    assert.equal(calls.some(call => call.tag === "orchestration.launchThread" || call.payload?.type === "message.dispatch"), false);
  });
});

test("a first message the engine did not take leaves the instructions owed to the next one", async () => {
  let down = true;
  await withChat(reply("Done."), async ({ client, calls }) => {
    await assert.rejects(client.prompt("One.", turn("task-1")), /engine is busy/);
    down = false;
    await client.prompt("Two.", turn("task-2"));
    assert.match(sentText(calls.filter(call => call.tag === "orchestration.launchThread").at(-1)!), /<amplefile_instructions>[\s\S]*Two\.$/);
  }, { refuse: tag => { if (down && tag === "orchestration.launchThread") throw new Error("The engine is busy."); } });
});

test("a message sent mid-turn steers the running turn, and is refused when none is running", async () => {
  await withChat((_messageId, send) => { setTimeout(() => { send("turn-item.updated", { id: "m1", type: "assistant_message", text: "Ok.", streaming: false }); send("run.updated", { status: "completed" }, false); }, 60); }, async ({ client, calls }) => {
    await assert.rejects(client.steer("Use blue."), isPiTurnNotRunningError);
    const running = client.prompt("Go.", turn("task-1"));
    await new Promise(resolve => setTimeout(resolve, 20));
    await client.steer("Use blue.");
    assert.deepEqual(calls.at(-1)?.payload.dispatchMode, { type: "steer_active" });
    await running;
  });
});

test("copying a Chat forks its session to the new Chat's thread, and reports when there is none to copy", async () => {
  await withChat(reply("Done."), async ({ client, calls, engine, folder }) => {
    assert.equal(await copyEngineConversation(engine, folder, "chat-1", "chat-2"), false);
    await client.prompt("Hello.", turn("task-1"));
    assert.equal(await copyEngineConversation(engine, folder, "chat-1", "chat-2"), true);
    const fork = calls.at(-1)!.payload;
    assert.deepEqual([fork.sourceThreadId, fork.targetThreadId], [engineThreadId(folder, "chat-1"), engineThreadId(folder, "chat-2")]);
  });
});

const reasoningConfig = { "server.getConfig": { providers: [{ instanceId: "codex", models: [{ slug: "some-model", capabilities: { optionDescriptors: [
  { id: "reasoningEffort", type: "select", role: "reasoning", options: [{ id: "low" }, { id: "medium", isDefault: true }, { id: "high" }] },
] } }] }] } };

test("a Chat offers its model's reasoning levels, and a chosen level goes with the next message", async () => {
  await withChat(reply("Ok."), async ({ client, calls }) => {
    const state = await client.getState();
    assert.deepEqual([state.thinkingLevel, state.thinkingLevels], ["medium", ["low", "medium", "high"]]);
    await assert.rejects(client.setThinkingLevel("enormous"), /no "enormous" reasoning level/);
    assert.deepEqual(await client.setThinkingLevel("high"), { level: "high", available: ["low", "medium", "high"] });
    await client.prompt("Think it through.", turn("task-1"));
    assert.deepEqual(calls.find(call => call.tag === "orchestration.launchThread")!.payload.modelSelection, { instanceId: "codex", model: "some-model", options: [{ id: "reasoningEffort", value: "high" }] });
    assert.equal((await client.getState()).thinkingLevel, "high");
  }, { answers: reasoningConfig });
});

test("a model with no reasoning levels offers none", async () => {
  await withChat(reply("Ok."), async ({ client }) => {
    assert.deepEqual((await client.getState()).thinkingLevels, []);
    assert.deepEqual(await client.setThinkingLevel("high"), { level: "off", available: [] });
  });
});

test("the Chat reports how full the harness says its context is", async () => {
  await withChat((_messageId, send) => {
    send("provider-turn.updated", { tokenUsage: { usedTokens: 50_000, maxTokens: 200_000 } });
    send("turn-item.updated", { id: "m1", type: "assistant_message", text: "Ok.", streaming: false });
    send("run.updated", { status: "completed" }, false);
  }, async ({ client, events }) => {
    await client.prompt("Hello.", turn("task-1"));
    const shown = events.find(event => event.type === "runtime") as any;
    assert.deepEqual([shown.runtime.usage.contextTokens, shown.runtime.usage.contextWindow, shown.runtime.usage.contextPercent], [50_000, 200_000, 25]);
    assert.equal((await client.getState()).usage.contextPercent, 25);
  });
});

test("compacting by hand sends the harness its compact command, shows no reply, and notes the compaction once", async () => {
  let noted = 0;
  await withChat((messageId, send) => {
    send("turn-item.updated", { id: `k-${messageId}`, type: "compaction", status: "in_progress" });
    send("turn-item.updated", { id: `k-${messageId}`, type: "compaction", status: "completed" });
    send("turn-item.updated", { id: `k-${messageId}`, type: "compaction", status: "completed" });
    send("turn-item.updated", { id: "m1", type: "assistant_message", text: "Ok.", streaming: false });
    send("run.updated", { status: "completed" }, false);
  }, async ({ client, events, calls }) => {
    await assert.rejects(client.compact(), /nothing to compact yet/);
    await client.prompt("One.", turn("task-1"));
    const shownBefore = events.filter(event => event.type !== "status").length;
    const presentation = client.getTurnPresentation();
    noted = 0;
    await client.compact("Keep the decisions.");
    assert.equal(sentText(calls.filter(call => call.payload?.type === "message.dispatch").at(-1)!), "/compact Keep the decisions.");
    assert.equal(noted, 1);
    assert.equal(events.filter(event => event.type !== "status").length, shownBefore);
    assert.deepEqual(client.getTurnPresentation(), presentation);
    assert.equal((await client.getState()).isCompacting, false);
  }, { options: { onContextCompacted: async () => { noted += 1; } } });
});

test("a picture attached to a turn is handed to the engine and sent with the message", async () => {
  const picture = { sourcePath: "cat.png", sourceFileName: "cat.png", sourceSizeBytes: 3, mode: "image", includedInPrompt: true, reason: null, estimatedTokens: 10, budgetTokens: 100, provenance: [], warnings: [], userLabel: "cat.png", detail: "", text: null, image: { data: Buffer.from("abc").toString("base64"), mimeType: "image/png", width: 1, height: 1, originalWidth: 1, originalHeight: 1 } };
  await withChat(reply("A cat."), async ({ client, calls }) => {
    await client.prompt("What is this?", { ...turn("task-1"), loadContextAttachments: async () => [picture as any] });
    const upload = calls.find(call => call.tag === "assets.persistChatAttachments")!;
    assert.deepEqual(upload.payload.attachments, [{ type: "image", name: "cat.png", mimeType: "image/png", sizeBytes: 3, dataUrl: "data:image/png;base64,YWJj" }]);
    const launch = calls.find(call => call.tag === "orchestration.launchThread")!;
    assert.deepEqual(launch.payload.initialMessage.attachments, [{ id: "stored-1" }]);
    assert.equal(upload.payload.messageId, launch.payload.initialMessage.messageId);
    assert.match(sentText(launch), /cat\.png/);
  }, { answers: { "assets.persistChatAttachments": { attachments: [{ id: "stored-1" }] } } });
});

test("a new Chat is titled by the engine from the person's first message", async () => {
  await withChat(reply("Done."), async ({ client, calls, emit }) => {
    assert.equal(await client.generateConversationTitle(), null);
    await client.prompt("Tidy the notes about the garden.", turn("task-1"));
    const launch = calls.find(call => call.tag === "orchestration.launchThread")!;
    assert.deepEqual([launch.payload.title, launch.payload.generateTitle], ["Tidy the notes about the garden.", true]);
    assert.deepEqual(calls.find(call => call.tag === "server.updateSettings")!.payload, { patch: { textGenerationModelSelection: { instanceId: "codex", model: "some-model" } } });
    const title = client.generateConversationTitle();
    setTimeout(() => emit({ kind: "event", event: { type: "thread.metadata-updated", payload: { title: "Garden Notes" } } }), 5);
    assert.equal(await title, "Garden Notes");
    assert.equal(await client.generateConversationTitle(), null);
  });
});

test("a Chat follows the harness and model chosen for its Connected Folder, and a change reaches its next message with the instructions again", async () => {
  let chosen = { id: "claudeAgent", model: "sonnet" };
  const asked: Array<string | undefined> = [];
  const folder = await mkdtemp(join(tmpdir(), "amplefile-engine-chat-"));
  const tools = await startHostToolServer();
  const { rpc, calls } = fakeEngine(reply("Ok."));
  const choices = { chosen: async (scope?: string) => { asked.push(scope); return chosen; } } as unknown as NonNullable<EngineChats["choices"]>;
  const client = new EngineConversationClient("chat-1", folder, { rpc, tools, choices }, { connectedFolderId: "folder-a" });
  try {
    await client.prompt("One.", turn("task-1"));
    assert.deepEqual(calls.find(call => call.tag === "orchestration.launchThread")!.payload.modelSelection, { instanceId: "claudeAgent", model: "sonnet" });
    assert.equal(asked[0], "folder-a");
    await client.prompt("Two.", turn("task-2"));
    assert.doesNotMatch(sentText(calls.filter(call => call.payload?.type === "message.dispatch").at(-1)!), /amplefile_instructions/);

    chosen = { id: "codex", model: "deep" };
    await client.prompt("Three.", turn("task-3"));
    const last = calls.filter(call => call.payload?.type === "message.dispatch").at(-1)!;
    assert.deepEqual(last.payload.modelSelection, { instanceId: "codex", model: "deep" });
    assert.match(sentText(last), /<amplefile_instructions>/);
    assert.deepEqual((await client.getState()).model, { provider: "codex", id: "deep", name: "deep" });
  } finally {
    await client.stop();
    await tools.close();
    await rm(folder, { recursive: true, force: true });
  }
});

test("a model named for one Chat must be a harness's own; a provider from elsewhere is refused with the names that work", async () => {
  const folder = await mkdtemp(join(tmpdir(), "amplefile-engine-chat-"));
  const tools = await startHostToolServer();
  const { rpc, calls } = fakeEngine(reply("Ok."));
  const choices = {
    chosen: async () => ({ id: "claudeAgent", model: "sonnet" }),
    list: async () => [{ id: "codex", name: "Codex", models: [{ id: "deep", name: "Deep" }] }],
  } as unknown as NonNullable<EngineChats["choices"]>;
  const client = new EngineConversationClient("chat-1", folder, { rpc, tools, choices });
  try {
    await assert.rejects(client.setModel("anthropic", "claude-something"), /"anthropic" is not a harness AmpleFile can run a Chat on\. Name one of Claude Code \(claudeAgent\)/);
    await assert.rejects(client.setModel("codex", "shallow"), /Codex has no model named shallow\./);
    await client.setModel("codex", "deep");
    await client.prompt("One.", turn("task-1"));
    assert.deepEqual(calls.find(call => call.tag === "orchestration.launchThread")!.payload.modelSelection, { instanceId: "codex", model: "deep" });
  } finally {
    await client.stop();
    await tools.close();
    await rm(folder, { recursive: true, force: true });
  }
});
