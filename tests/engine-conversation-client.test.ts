import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { isTurnCancelledError, TurnFailure, type ChatTurnEvent } from "../src/local/agent/chat-turn.js";
import { copyEngineConversation, EngineConversationClient, engineThreadId, type EngineChats, type EngineConversationClientOptions } from "../src/local/engine/engine-conversation-client.js";
import { HarnessChoices } from "../src/local/engine/harness-choices.js";
import { EngineDisconnected, EngineStopped, EngineTimeout } from "../src/local/engine/engine-rpc.js";
import { appendMessage } from "../src/local/agent/chat-store.js";
import { startHostToolServer } from "../src/local/engine/host-tools.js";
import { delegationIds, fakeEngine, reply as scriptedReply } from "./support/engine.js";

async function withChat<Result>(script: Parameters<typeof fakeEngine>[0], body: (chat: { client: EngineConversationClient; events: ChatTurnEvent[]; calls: Array<{ tag: string; payload: any }>; engine: EngineChats; folder: string; checklists: any[]; emit: (frame: unknown) => void }) => Promise<Result>, extra: { title?: Parameters<typeof fakeEngine>[4]; answers?: Record<string, unknown>; options?: EngineConversationClientOptions; refuse?: (tag: string, payload: any) => void } = {}) {
  const folder = await mkdtemp(join(tmpdir(), "amplefile-engine-chat-"));
  const tools = await startHostToolServer();
  const { rpc, calls, emit } = fakeEngine(script, extra.answers, extra.refuse, tools, extra.title);
  const engine: EngineChats = { rpc, tools, harness: { id: "codex", model: "some-model" } };
  const checklists: any[] = [];
  const client = new EngineConversationClient("chat-1", folder, engine, {
    workerInstructions: async () => "Write in British English.",
    checklist: { set: async input => { checklists.push(input); return { items: input.items } as any; } },
    ...extra.options,
  });
  const events: ChatTurnEvent[] = [];
  client.on("event", event => events.push(event));
  try {
    return await body({ client, events, calls, engine, folder, checklists, emit: frame => emit(engineThreadId(folder, "chat-1"), frame) });
  } finally {
    await client.stop();
    await tools.close();
    await rm(folder, { recursive: true, force: true });
  }
}

const reply = scriptedReply;
const turn = (taskId: string) => ({ connectedFolderTurn: { taskId } as any });
const sentText = (call: { payload: any }) => call.payload.initialMessage?.text ?? call.payload.text;

test("a Chat's first turn starts its session with the Chat's instructions, and later turns send only the message", async () => {
  await withChat(reply("Done."), async ({ client, events, calls, folder }) => {
    assert.equal(await client.prompt("Tidy the notes.", turn("task-1")), "Done.");
    const launch = calls.find(call => call.tag === "orchestration.launchThread")!;
    assert.equal(launch.payload.threadId, engineThreadId(folder, "chat-1"));
    assert.deepEqual(launch.payload.modelSelection, { instanceId: "codex", model: "some-model" });
    assert.match(sentText(launch), /<amplefile_instructions>[\s\S]*Connected Folder's Worker in AmpleFile[\s\S]*Write in British English\.[\s\S]*<\/amplefile_instructions>[\s\S]*Tidy the notes\.$/);

    assert.deepEqual(events.map(event => [event.type, event.turnId]), [["assistant_delta", "task-1"], ["assistant_message", "task-1"], ["assistant_message", "task-1"]]);
    assert.equal(client.getTurnUsage("next-task"), null);
    assert.deepEqual(client.getTurnUsage("task-1"), { provider: "codex", modelId: "some-model", inputTokens: 12, outputTokens: 3 });
    assert.equal(client.getTurnPresentation()?.segments.at(-1)?.kind, "final");

    await client.prompt("And the list.", turn("task-2"));
    assert.doesNotMatch(sentText(calls.filter(call => call.payload.type === "message.dispatch").at(-1)!), /amplefile_instructions/);
  });
});

test("cold Chats share one project creation, launch directly, and reuse the persisted project", async () => {
  await withChat(reply("Done."), async ({ client, engine, folder, calls }) => {
    const second = new EngineConversationClient("second", folder, engine);
    const secondLookedUp = Promise.withResolvers<void>();
    const call = engine.rpc.call.bind(engine.rpc);
    engine.rpc.call = async <T>(tag: string, input?: any): Promise<T> => {
      const result = await call<T>(tag, input);
      if (tag === "orchestration.getThreadTitles" && input.threadIds.includes(engineThreadId(folder, "second"))) secondLookedUp.resolve();
      return result;
    };
    let snapshots = 0;
    const readProject = engine.rpc.projects.bind(engine.rpc);
    const reading = Promise.withResolvers<void>();
    const release = Promise.withResolvers<void>();
    engine.rpc.projects = async () => {
      snapshots++;
      reading.resolve();
      await release.promise;
      return readProject();
    };
    const first = client.prompt("First.");
    await reading.promise;
    const other = second.prompt("Second.");
    await secondLookedUp.promise;
    await new Promise<void>(resolve => setImmediate(resolve));
    assert.equal(snapshots, 1, "both first turns wait on the same project lookup");
    assert.equal(calls.some(call => call.tag === "orchestration.launchThread"), false);
    release.resolve();
    assert.deepEqual(await Promise.all([first, other]), ["Done.", "Done."]);
    await second.stop();
    // A new client/link has no in-memory record of the earlier project.
    const reopened = new EngineConversationClient("third", folder, { ...engine, rpc: { ...engine.rpc } });
    assert.equal(await reopened.prompt("Third."), "Done.");
    await reopened.stop();
    assert.equal(calls.filter(call => call.tag === "projects.mutate").length, 1);
    assert.equal(calls.filter(call => call.tag === "orchestration.launchThread").length, 3);
    assert.equal(calls.some(call => call.payload.type === "message.dispatch"), false);
  });
});

test("a lost project acknowledgement reuses the committed project before launching the first thread", async () => {
  await withChat(reply("Done."), async ({ client, engine, calls }) => {
    const rpc = engine.rpc;
    rpc.bindTurn = async () => ({
      rpc: { ...rpc, call: async <T>(tag: string, input?: unknown) => {
        const result = await rpc.call<T>(tag, input);
        if (tag === "projects.mutate") throw new EngineDisconnected();
        return result;
      } },
      reconnect: async () => rpc,
    });
    assert.equal(await client.prompt("First."), "Done.");
    assert.equal(calls.filter(call => call.tag === "projects.mutate").length, 1);
    assert.equal(calls.filter(call => call.tag === "orchestration.launchThread").length, 1);
  });
});

test("a persisted thread whose projection is briefly unavailable retries the same dispatch", async () => {
  let refused = false;
  await withChat(reply("Done."), async ({ client, calls }) => {
    await client.prompt("First.");
    assert.equal(await client.prompt("Second."), "Done.");
    const attempts = calls.filter(call => call.payload.type === "message.dispatch");
    assert.equal(attempts.length, 2);
    assert.deepEqual(attempts[0], attempts[1]);
    assert.equal(calls.filter(call => call.tag === "orchestration.launchThread").length, 1);
  }, { refuse: (_tag, payload) => {
    if (!refused && payload?.type === "message.dispatch") {
      refused = true;
      throw new Error(`No orchestration projection exists for thread ${payload.threadId}.`);
    }
  } });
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
  let previous: (() => Promise<any>) | undefined;
  let stale: any;
  await withChat((_messageId, send, engineTurn) => {
    void (async () => {
      if (previous) stale = await previous();
      const callTool = () => engineTurn.callTool("checklist", { items: [{ text: "Tidy", status: "pending" }] });
      await callTool();
      previous = callTool;
      send("run.updated", { status: "completed" }, false);
    })();
  }, async ({ client, checklists }) => {
    await client.prompt("Make a list.", turn("task-7"));
    await client.prompt("Another list.", turn("task-8"));
    assert.deepEqual(checklists.map(list => list.taskId), ["task-7", "task-8"]);
    assert.equal(stale.result.isError, true);
    assert.equal((await previous!()).result.isError, true);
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
    await assert.rejects(client.prompt("Open the calculator.", turn("computer-task")), isTurnCancelledError);
    assert.deepEqual(asked, [{ cwd: folder }]);
    assert.ok(listed.includes("checklist") && listed.includes("find_roots"), listed.join(", "));
    await client.stop();
    assert.equal(closed, 1);
  }, { options: { computer: {
    status: () => ({ state: "unknown", detail: "", checkedAt: "" }),
    setup: async () => ({ state: "unknown", detail: "", checkedAt: "" }),
    async tools(chat) {
      asked.push({ cwd: chat.cwd });
      takeOver = () => chat.stop?.();
      return { tools: [{ name: "find_roots", description: "Lists windows.", parameters: { type: "object", properties: {} }, execute: async () => ({ content: [] }) }], close: async () => { closed += 1; } };
    },
    shutdown: async () => {},
  } } });
});

test("a Mac whose computer helper cannot load still chats, without the computer's tools", async () => {
  let listTools: () => Promise<any> = async () => undefined;
  let listed: string[] = [];
  await withChat((messageId, send, turn) => {
    void listTools().then(answer => {
      listed = answer.result.tools.map((tool: { name: string }) => tool.name);
      reply("Hello.")(messageId, send, turn);
    });
  }, async ({ client, engine, folder }) => {
    listTools = async () => (await fetch(engine.tools.url, {
      method: "POST",
      headers: { "content-type": "application/json", authorization: `Bearer ${engine.tools.token}`, "x-amplefile-thread": engineThreadId(folder, "chat-1") },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/list" }),
    })).json();
    assert.equal(await client.prompt("Hi.", turn("computer-task")), "Hello.");
    assert.ok(listed.includes("checklist") && !listed.includes("find_roots"), listed.join(", "));
  }, { options: { computer: {
    status: () => ({ state: "unknown", detail: "", checkedAt: "" }),
    setup: async () => ({ state: "unknown", detail: "", checkedAt: "" }),
    tools: async () => { throw new Error("The helper is missing."); },
    shutdown: async () => {},
  } } });
});

test("a finished file change is shown with its diff and reported as a file the turn wrote", async () => {
  const written: unknown[] = [];
  await withChat((_messageId, send) => {
    send("turn-item.updated", { id: "f1", type: "file_change", status: "completed", fileName: "notes.txt", diffStr: "-red\n+blue" });
    send("turn-item.updated", { id: "m1", type: "assistant_message", text: "Changed.", streaming: false });
    send("run.updated", { status: "completed" }, false);
  }, async ({ client, events, folder }) => {
    await client.prompt("Change it.", turn("task-1"));
    assert.ok(events.find(event => event.type === "tool" && event.phase === "complete")?.editDetail);
    assert.deepEqual(client.getTurnWorkTrail()[0]?.edit, { path: "notes.txt", diff: "-red\n+blue", truncated: false });
    assert.deepEqual(written, [{ path: join(folder, "notes.txt"), taskId: "task-1" }]);
    assert.deepEqual(client.getTurnWorkTrail().map(row => [row.toolName, row.phase]), [["edit", "complete"]]);
  }, { options: { onFileWrite: async write => { written.push(write); } } });
});

test("a picture the harness made with its own tool shows on the step that made it", async () => {
  const pictures = await mkdtemp(join(tmpdir(), "amplefile-harness-picture-"));
  const savedPath = join(pictures, "exec-1.png");
  await writeFile(savedPath, "png bytes");
  const kept: Array<{ bytes: string; mimeType: string }> = [];
  try {
    await withChat((_messageId, send) => {
      send("turn-item.updated", { id: "p1", type: "dynamic_tool", toolName: "image_gen.imagegen", title: "Generate image", status: "running", input: {} });
      send("turn-item.updated", { id: "p1", type: "dynamic_tool", toolName: "image_gen.imagegen", title: "Generate image", status: "completed", input: { prompt: "A red apple." }, outputOmitted: true });
      send("turn-item.updated", { id: "m1", type: "assistant_message", text: "Made it.", streaming: false });
      send("run.updated", { status: "completed" }, false);
    }, async ({ client, events, engine }) => {
      const stream = engine.rpc.stream.bind(engine.rpc);
      engine.rpc.stream = (tag, input, receive) => stream(tag, input, frame => {
        receive(frame);
        receive(frame);
      });
      await client.prompt("Draw an apple.", turn("task-1"));
      assert.deepEqual(kept, [{ bytes: "png bytes", mimeType: "image/png" }]);
      const step = events.filter(event => event.type === "tool").at(-1)!;
      assert.deepEqual([step.toolName, step.phase, step.detail, step.image], ["generate_image", "complete", "A red apple.", { id: "kept-1", name: "Picture.png", mimeType: "image/png" }]);
      assert.deepEqual(client.getTurnWorkTrail().map(row => row.image), [{ id: "kept-1", name: "Picture.png", mimeType: "image/png" }]);
    }, {
      answers: { "orchestration.getTurnItem": { item: { output: { status: "completed", savedPath } } } },
      options: { imageStore: { save: async (bytes, mimeType, name) => { kept.push({ bytes: bytes.toString(), mimeType }); return { id: "kept-1", name, file: savedPath }; } } },
    });
  } finally {
    await rm(pictures, { recursive: true, force: true });
  }
});

test("a run the harness fails is a turn failure that keeps what was written so far", async () => {
  await withChat((_messageId, send) => {
    send("turn-item.updated", { id: "m1", type: "assistant_message", text: "Half an ans", streaming: true });
    send("turn-item.updated", { id: "root-error", type: "error", status: "failed", failure: { message: "The model is overloaded." } });
    send("run.updated", { status: "failed" }, false);
  }, async ({ client }) => {
    await assert.rejects(client.prompt("Go.", turn("task-1")), (error: unknown) =>
      error instanceof TurnFailure && error.message === "The model is overloaded." && error.partialText === "Half an ans" && error.provider === "codex");
  });
});

test("a large Chat recovers a missed completion from its last observed Engine sequence", async () => {
  let userMessageId = "";
  await withChat(id => { userMessageId = id; }, async ({ client, engine }) => {
    const rpc = engine.rpc;
    const runId = "large-chat-run";
    const connection = { ...rpc, stream(_tag: string, input: any, receive: (frame: unknown) => void) {
      if (!input.acceptBoundedSnapshot) throw new Error("Full thread exceeds the socket frame limit.");
      if (input.afterSequence === undefined) {
        receive({ kind: "snapshot", snapshotSequence: 40, projection: { runs: [{ id: runId, userMessageId, status: "running" }], turnItems: [{ id: userMessageId, type: "user_message", messageId: userMessageId, runId, ordinal: 0 }] } });
        receive({ kind: "event", sequence: 41, event: { type: "turn-item.updated", runId, payload: { id: "answer", type: "assistant_message", text: "Recovered.", streaming: false } } });
        return { done: Promise.reject(new EngineDisconnected()), cancel() {} };
      }
      if (input.afterSequence !== 41 && input.afterSequence !== 42) throw new Error("Unexpected replay cursor.");
      receive({ kind: "event", sequence: 42, event: { type: "run.updated", payload: { id: runId, status: "completed" } } });
      receive({ kind: "synchronized" });
      return { done: new Promise(() => {}), cancel() {} };
    } };
    rpc.bindTurn = async () => ({ rpc: connection, reconnect: async () => connection });
    assert.equal(await client.prompt("Finish.", turn("task")), "Recovered.");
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
    await assert.rejects(running, isTurnCancelledError);
    assert.ok(calls.some(call => call.payload.type === "run.interrupt"));
    await new Promise(resolve => setTimeout(resolve, 80));
    assert.equal(events.filter(event => event.type === "assistant_delta").length, 1);
    assert.equal(await client.abort(), false, "nothing is running any more");
  });
});

test("an acknowledged interrupt holds the Chat until the Engine reports the run ended", async t => {
  let finish!: () => void;
  const writing = Promise.withResolvers<void>();
  const recorded = Promise.withResolvers<void>();
  await withChat((_id, send) => {
    finish = () => {
      send("turn-item.updated", { id: "late-write", type: "file_change", status: "completed", fileName: "during-stop.md", diffStr: "+written" });
      send("run.updated", { status: "interrupted" }, false);
    };
  }, async ({ client, engine }) => {
    const subscribed = Promise.withResolvers<void>();
    const interrupted = Promise.withResolvers<void>();
    const stream = engine.rpc.stream.bind(engine.rpc);
    const call = engine.rpc.call.bind(engine.rpc);
    engine.rpc.stream = (...args) => {
      const result = stream(...args);
      subscribed.resolve();
      return result;
    };
    engine.rpc.call = <T>(tag: string, payload?: any) => {
      if (payload?.type === "run.interrupt") {
        interrupted.resolve();
        return Promise.resolve({} as T);
      }
      return call<T>(tag, payload);
    };
    const running = client.prompt("Work.", turn("task"));
    const stopped = assert.rejects(running, isTurnCancelledError);
    await subscribed.promise;
    t.mock.timers.enable({ apis: ["setTimeout"] });
    await client.abort();
    await interrupted.promise;
    t.mock.timers.tick(20_000);
    await new Promise(resolve => setImmediate(resolve));
    await assert.rejects(client.prompt("Next."), /already running/);
    finish();
    t.mock.timers.tick(1_000);
    await writing.promise;
    await assert.rejects(client.prompt("While the write is being attributed."), /already running/);
    recorded.resolve();
    await stopped;
    t.mock.timers.reset();
  }, { options: { onFileWrite: async ({ path }) => {
    assert.ok(path.endsWith("/during-stop.md"));
    writing.resolve();
    await recorded.promise;
  } } });
});

test("Stop while the message is still being put together sends the harness nothing", async () => {
  await withChat(reply("Done."), async ({ client, calls }) => {
    const running = client.prompt("Go.", { ...turn("task-1"), loadContextAttachments: async () => { await new Promise(resolve => setTimeout(resolve, 60)); return []; } });
    await new Promise(resolve => setTimeout(resolve, 10));
    assert.equal(await client.abort(), true);
    await assert.rejects(running, isTurnCancelledError);
    assert.equal(calls.some(call => call.tag === "orchestration.launchThread" || call.payload?.type === "message.dispatch"), false);
  });
});

test("Stop during model lookup fences dispatch after the lookup returns", async () => {
  await withChat(reply("Should never run."), async ({ client, engine, calls }) => {
    const began = Promise.withResolvers<void>();
    const resume = Promise.withResolvers<void>();
    const call = engine.rpc.call.bind(engine.rpc);
    engine.harness = { id: "codex", model: "some-model", thinking: "high" };
    engine.rpc.call = async <T>(tag: string, payload?: unknown) => {
      if (tag === "server.getConfig") {
        began.resolve();
        await resume.promise;
      }
      return call<T>(tag, payload);
    };
    const running = client.prompt("Go.", turn("task-1"));
    await began.promise;
    await client.abort();
    resume.resolve();
    await assert.rejects(running, isTurnCancelledError);
    assert.equal(calls.some(call => call.tag === "orchestration.launchThread" || call.payload?.type === "message.dispatch"), false);
  });
});

test("a missing local session receives the portable history through its last saved reply", async () => {
  await withChat(reply("Second option."), async ({ client, folder, calls }) => {
    const at = new Date().toISOString();
    for (const [role, content] of [["user", "Give me options."], ["assistant", "Red or blue."], ["user", "Unfinished draft."]] as const) {
      await appendMessage(folder, "chat-1", { id: content, role, content, createdAt: at });
    }
    await client.prompt("Use the second option.", turn("continued"));
    const launched = sentText(calls.find(call => call.tag === "orchestration.launchThread")!);
    assert.match(launched, /Give me options\.[\s\S]*Red or blue\.[\s\S]*Use the second option\.$/);
    assert.doesNotMatch(launched, /Unfinished draft/);
    assert.equal(await client.generateConversationTitle(), null, "moving a Chat does not start another naming operation");
  });
});

test("an ordinary reply cannot confirm compaction", async () => {
  await withChat(reply("Done."), async ({ client }) => {
    await client.prompt("Start.", turn("task"));
    await assert.rejects(client.compact(), /did not confirm/);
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

for (const delivered of [true, false]) {
  test(delivered ? "a steer recovers its Engine acknowledgement after its target turn ends"
    : "Stop fences an undelivered steer while its connection is interrupted", async () => {
    let finish!: () => void;
    await withChat((id, send, context) => { finish = () => reply("Adjusted.")(id, send, context); }, async ({ client, engine }) => {
      const rpc = engine.rpc;
      const ready = Promise.withResolvers<void>();
      rpc.bindTurn = async () => ({
        rpc: {
          ...rpc,
          stream(tag, input, receive) {
            const subscription = rpc.stream(tag, input, receive);
            ready.resolve();
            return subscription;
          },
          async call<T>(tag: string, input?: any) {
            if (input?.dispatchMode?.type === "steer_active") {
              if (delivered) {
                await rpc.call<T>(tag, input);
                finish();
              } else {
                await client.abort();
              }
              throw new EngineDisconnected();
            }
            return rpc.call<T>(tag, input);
          },
        },
        reconnect: async () => rpc,
      });
      await assert.rejects(client.steer("Use blue.", "task-1", "steer-1"), { code: "turn_settled" });
      const running = client.prompt("Go.", turn("task-1"));
      await ready.promise;
      await assert.rejects(client.steer("Wrong turn.", "task-2", "steer-2"), { code: "turn_settled" });
      const steering = client.steer("Use blue.", "task-1", "steer-1");
      if (delivered) {
        await steering;
        assert.equal(await running, "Adjusted.");
      } else {
        await assert.rejects(steering, { code: "turn_settled" });
        await assert.rejects(running, isTurnCancelledError);
      }
    });
  });
}

test("copying a Chat forks its session to the new Chat's thread, and reports when there is none to copy", async () => {
  await withChat(reply("Done."), async ({ client, calls, engine, folder }) => {
    assert.equal(await copyEngineConversation(engine, folder, "chat-1", "chat-2", "absent"), false);
    await client.prompt("Hello.", turn("task-1"));
    assert.equal(await copyEngineConversation(engine, folder, "chat-1", "chat-2", client.completedRunId("task-1")!), true);
    const fork = calls.at(-1)!.payload;
    assert.deepEqual([fork.sourceThreadId, fork.targetThreadId], [engineThreadId(folder, "chat-1"), engineThreadId(folder, "chat-2")]);
  });
});

const reasoningConfig = { "server.getConfig": { providers: [{ instanceId: "codex", models: [{ slug: "some-model", capabilities: { optionDescriptors: [
  { id: "reasoningEffort", type: "select", role: "reasoning", options: [{ id: "low" }, { id: "medium", isDefault: true }, { id: "high" }] },
] } }] }] } };

test("a Chat offers its model's reasoning levels, and a chosen level goes with the next message", async () => {
  await withChat(reply("Ok."), async ({ client, calls, engine, folder }) => {
    const state = await client.getState();
    assert.deepEqual([state.thinkingLevel, state.thinkingLevels], ["medium", ["low", "medium", "high"]]);
    await assert.rejects(client.setThinkingLevel("enormous"), /no "enormous" reasoning level/);
    assert.deepEqual(await client.setThinkingLevel("high"), { level: "high", available: ["low", "medium", "high"] });
    engine.harness = { ...engine.harness!, thinking: "low" };
    assert.equal((await client.getState()).thinkingLevel, "high");
    await client.prompt("Think it through.", turn("task-1"));
    assert.deepEqual(calls.find(call => call.tag === "orchestration.launchThread")!.payload.modelSelection, { instanceId: "codex", model: "some-model", options: [{ id: "reasoningEffort", value: "high" }] });
    const rebuilt = new EngineConversationClient("chat-1", folder, engine);
    assert.equal((await rebuilt.getState()).thinkingLevel, "high");
    const other = new EngineConversationClient("chat-2", folder, engine);
    assert.equal((await other.getState()).thinkingLevel, "low");
  }, { answers: reasoningConfig });
});

test("a model with no reasoning levels offers none", async () => {
  await withChat(reply("Ok."), async ({ client }) => {
    assert.deepEqual((await client.getState()).thinkingLevels, []);
    assert.deepEqual(await client.setThinkingLevel("off"), { level: "off", available: [] });
    await assert.rejects(client.setThinkingLevel("high"), /This model has no "high" reasoning level\./);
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
    await client.setModel("codex", "smaller");
    assert.equal((await client.getState()).usage.contextWindow, null);
    await client.prompt("Another.", { ...turn("task-2"), loadContextAttachments: async budget => {
      assert.equal(budget, 48_000);
      return [];
    } });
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
    await assert.rejects(client.compact("Keep the decisions."), /without instructions/);
    await client.compact();
    assert.equal(sentText(calls.filter(call => call.payload?.type === "message.dispatch").at(-1)!), "/compact");
    assert.equal(noted, 1);
    assert.equal(events.filter(event => event.type !== "status").length, shownBefore);
    assert.deepEqual(client.getTurnPresentation(), presentation);
    assert.equal((await client.getState()).isCompacting, false);
  }, { options: { onContextCompacted: async () => { noted += 1; } } });
});

test("manual compaction follows the live catalog and sends preservation instructions to Pi", async () => {
  const commands: { name: string; input?: { hint: string } }[] = [];
  const answers = { "server.getConfig": { providers: [{ instanceId: "pi", installed: true, status: "ready",
    models: [{ slug: "test" }], slashCommands: commands }] } };
  const received: string[] = [];
  await withChat((id, send, input) => {
    received.push(input.text);
    send("turn-item.updated", { id: `compact-${id}`, type: "compaction", status: "completed" });
    send("run.updated", { status: "completed" }, false);
  }, async ({ client, engine }) => {
    engine.harness = { id: "pi", model: "test" };
    await client.prompt("Start.", turn("first"));
    assert.equal((await client.getState()).canCompact, false);
    await assert.rejects(client.compact(), /does not offer compaction/);
    assert.equal(received.length, 1);
    commands.push({ name: "compact", input: { hint: "Optional instructions" } });
    assert.equal((await client.getState()).canCompact, true);
    await client.compact("Keep the decisions.");
    assert.equal(received[1], "/compact Keep the decisions.");
  }, { answers });
});

test("a picture attached to a turn is handed to the engine and sent with the message", async () => {
  const picture = { sourcePath: "cat.png", sourceFileName: "cat.png", sourceSizeBytes: 3, mode: "image", includedInPrompt: true, reason: null, estimatedTokens: 10, budgetTokens: 100, provenance: [], warnings: [], userLabel: "cat.png", detail: "", text: null, image: { bytes: Buffer.from("abc"), mimeType: "image/png", width: 1, height: 1, originalWidth: 1, originalHeight: 1 } };
  await withChat(reply("A cat."), async ({ client, calls }) => {
    await client.prompt("What is this?", { ...turn("task-1"), loadContextAttachments: async () => [picture as any] });
    const upload = calls.find(call => call.tag === "pictureUpload")!;
    assert.deepEqual(upload.payload.bytes, Buffer.from("abc"));
    const launch = calls.find(call => call.tag === "orchestration.launchThread")!;
    assert.deepEqual(launch.payload.initialMessage.attachments, [{ type: "image", id: "stored-1", name: "cat.png", mimeType: "image/png", sizeBytes: 3 }]);
    assert.match(sentText(launch), /cat\.png/);
  });
});

test("concurrent Chat titles use each initiating model and preserve the Engine's text generation settings", async () => {
  const settings = { textGenerationModelSelection: { instanceId: "pi", model: "other" } };
  await withChat(reply("Done."), async ({ client, engine, folder }) => {
    const other = new EngineConversationClient("other-chat", folder, engine);
    try {
      await other.setModel("claudeAgent", "sonnet");
      await Promise.all([client.prompt("Meeting notes."), other.prompt("Weekly budget.")]);
      assert.deepEqual(await Promise.all([other.generateConversationTitle(), client.generateConversationTitle()]),
        ["sonnet / Weekly budget.", "some-model / Meeting notes."]);
      assert.deepEqual(await engine.rpc.call("server.getSettings"), settings);
    } finally {
      await other.stop();
    }
  }, { answers: { "server.getSettings": settings }, title: (seed, selection) => selection.model + " / " + seed });
});

test("a new Chat is titled by the engine from the person's first message", async () => {
  await withChat(reply("Done."), async ({ client, calls, emit }) => {
    assert.equal(await client.generateConversationTitle(), null);
    await client.prompt("Tidy the notes about the garden.", turn("task-1"));
    const launch = calls.find(call => call.tag === "orchestration.launchThread")!;
    assert.deepEqual([launch.payload.title, launch.payload.generateTitle], ["Tidy the notes about the garden.", true]);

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
  const { rpc, calls } = fakeEngine(reply("Ok."), { "server.getConfig": { providers: [
    { instanceId: "codex", installed: true, status: "ready", models: [{ slug: "deep" }] },
  ] } });
  const choices = new HarnessChoices(rpc, join(folder, "choices.json"), { id: "claudeAgent", model: "sonnet" });
  const client = new EngineConversationClient("chat-1", folder, { rpc, tools, choices });
  try {
    await assert.rejects(client.setModel("anthropic", "claude-something"), /"anthropic" is not a harness AmpleFile can run a Chat on\. Name one of Claude Code \(claudeAgent\)/);
    await assert.rejects(client.setModel("codex", "shallow"), /Codex has no model named shallow\./);
    await client.setModel("codex", "deep");
    const rebuilt = new EngineConversationClient("chat-1", folder, { rpc, tools, choices: new HarnessChoices(rpc, join(folder, "choices.json")) });
    await rebuilt.prompt("One.", turn("task-1"));
    await rebuilt.stop();
    assert.deepEqual(calls.find(call => call.tag === "orchestration.launchThread")!.payload.modelSelection, { instanceId: "codex", model: "deep" });
  } finally {
    await client.stop();
    await tools.close();
    await rm(folder, { recursive: true, force: true });
  }
});

test("a lost dispatch acknowledgment is reconciled once, including Stop before or after admission", { timeout: 15_000 }, async () => {
  for (const existing of [false, true]) {
    for (const accepted of [false, true]) {
      for (const stop of [false, true]) {
        let runs = 0;
        await withChat((id, send, script) => { runs++; reply("Done.")(id, send, script); }, async ({ client, engine }) => {
          if (existing) await client.prompt("First.");
          const dropped = Promise.withResolvers<void>();
          const recovered = Promise.withResolvers<void>();
          const rpc = engine.rpc;
          rpc.bindTurn = async () => ({
            rpc: { ...rpc, call: async <T>(tag: string, payload?: any): Promise<T> => {
              const dispatch = existing ? payload?.type === "message.dispatch" : tag === "orchestration.launchThread";
              if (!dispatch) return rpc.call<T>(tag, payload);
              if (accepted) await rpc.call(tag, payload);
              dropped.resolve();
              throw new EngineDisconnected();
            } },
            reconnect: async () => { await recovered.promise; return rpc; },
          });
          const second = client.prompt("Next.");
          await dropped.promise;
          if (stop) await client.abort();
          recovered.resolve();
          if (stop) await assert.rejects(second, isTurnCancelledError);
          else assert.equal(await second, "Done.");
          assert.equal(runs, Number(existing) + Number(accepted || !stop));
        });
      }
    }
  }
});

test("a retried tool call shares its result and refuses changed arguments", async () => {
  await withChat((id, send, script) => {
    void (async () => {
      const args = { amplefileCall: id.slice(0, -6) + "000001", items: [{ text: "Check", status: "pending" }] };
      const [first, second] = await Promise.all([script.callTool("checklist", args), script.callTool("checklist", args)]);
      const conflicting = await script.callTool("checklist", { ...args, items: [] });
      const repeated = await script.callTool("checklist", args);
      reply(JSON.stringify([first.result, second.result, repeated.result, conflicting.result.isError]))(id, send, script);
    })();
  }, async ({ client, checklists }) => {
    const [first, second, repeated, refused] = JSON.parse(await client.prompt("Track this.", turn("task")));
    assert.deepEqual([second, repeated, refused, checklists.length], [first, first, true, 1]);
  });
});

test("Stop and loss of the Engine withdraw a live question without answering or replaying it", { timeout: 5000 }, async () => {
  for (const stop of [true, false]) {
    const waiting = Promise.withResolvers<void>();
    const disconnected = Promise.withResolvers<void>();
    await withChat((_id, send) => {
      send("runtime-request.updated", { id: "ask", kind: "user_input", status: "pending" });
      send("turn-item.updated", { id: "field", type: "user_input_request", requestId: "ask",
        questions: [{ id: "note", question: "What should I include?", options: [] }] });
    }, async ({ client, engine, calls }) => {
      const rpc = engine.rpc;
      const stream = rpc.stream.bind(rpc);
      const bound = { ...rpc, stream: (...args: Parameters<typeof stream>) => {
        const subscription = stream(...args);
        return { ...subscription, done: Promise.race([subscription.done, disconnected.promise]) };
      } };
      rpc.bindTurn = async () => ({ rpc: bound, reconnect: async () => { throw new EngineStopped(); } });
      const pending = client.prompt("Ask me.", turn("task"));
      await waiting.promise;
      await new Promise(resolve => setImmediate(resolve));
      assert.equal(client.runtimeQuestions("task")[0]?.requestId, "ask");
      if (stop) {
        await client.abort();
        await assert.rejects(pending, isTurnCancelledError);
      } else {
        disconnected.resolve();
        await assert.rejects(pending, /The question was not answered/);
      }
      assert.deepEqual(client.runtimeQuestions("task"), []);
      await assert.rejects(client.answerRuntimeQuestion("task", "ask", { note: "The date" }));
      assert.equal(calls.filter(call => call.tag === "orchestration.launchThread").length, 1);
      assert.equal(calls.filter(call => call.payload?.type === "runtime-request.respond").length, 0);
    }, { options: { onQuestionWaitChanged: async () => waiting.resolve() } });
  }
});

test("a harness that interrupts itself leaves a recoverable failure with the partial reply", async () => {
  await withChat((_id, send) => {
    send("turn-item.updated", { id: "note", type: "assistant_message", text: "I found two files." });
    send("run.updated", { status: "interrupted" }, false);
  }, async ({ client }) => {
    await assert.rejects(client.prompt("Which files?"), error => error instanceof TurnFailure &&
      error.kind === "interrupted" && error.partialText === "I found two files.");
  });
});

test("a completed bounded snapshot recovers only the local run through its starting message", async () => {
  await withChat((_id, send) => {
    send("turn-item.updated", { id: "first", type: "assistant_message", text: "I checked the notes." });
    send("turn-item.updated", { id: "file", type: "file_change", status: "completed", changes: [{ path: "notes.txt" }], diffStr: "+updated" });
    send("turn-item.updated", { id: "last", type: "assistant_message", text: "The notes are ready." });
    send("run.updated", { status: "completed" });
  }, async ({ client, engine }) => {
    const rpc = engine.rpc;
    const stream = rpc.stream.bind(rpc);
    let older: any[];
    rpc.stream = (tag, input, receive) => stream(tag, input, (frame: any) => {
      if (frame.kind === "snapshot") {
        older = frame.projection.turnItems.slice(0, -1);
        frame.projection.turnItems = frame.projection.turnItems.slice(-1);
        frame.hasMoreHistory = true;
        frame.historyCursor = "recent";
      }
      receive(frame);
    });
    rpc.historyPage = async (threadId, cursor) => {
      const local = (item: any) => ({ sourceThreadId: threadId, visibility: "local", item });
      if (cursor === "recent") return { nextCursor: "start", hasMoreHistory: true, items: [
        { ...local({ ...older[1], id: "foreign", text: "Someone else's reply." }), visibility: "inherited" }, local(older[2]),
      ] };
      assert.equal(cursor, "start");
      return { nextCursor: "ancient", hasMoreHistory: true, items: [
        local({ ...older[1], runId: "previous", text: "An earlier run." }), local(older[0]), local(older[1]),
      ] };
    };
    assert.equal(await client.prompt("Review these."), "I checked the notes.\n\nThe notes are ready.");
    assert.deepEqual(client.getTurnWorkTrail().map(row => row.detail), ["notes.txt"]);
  });
});

test("cyclic or exhausted history cannot commit a fragment as a successful reply", async () => {
  await withChat(reply("End of the answer."), async ({ client, engine }) => {
    const stream = engine.rpc.stream.bind(engine.rpc);
    engine.rpc.stream = (tag, input, receive) => stream(tag, input, (frame: any) => {
      if (frame.kind === "snapshot") {
        frame.projection.turnItems = frame.projection.turnItems.filter((row: any) => row.type !== "user_message");
        Object.assign(frame, { historyCursor: "older", hasMoreHistory: true });
      }
      receive(frame);
    });
    for (const hasMoreHistory of [true, false]) {
      engine.rpc.historyPage = async () => ({ nextCursor: hasMoreHistory ? "older" : null, hasMoreHistory, items: [] });
      await assert.rejects(client.prompt("Review."), error => error instanceof TurnFailure &&
        /recover.*history/.test(error.message) && error.partialText === "End of the answer.");
    }
  });
});

test("the owning Chat stays open through T3’s completion message and returns its final reply", { timeout: 4000 }, async () => {
  const pending = Promise.withResolvers<void>();
  let finish!: () => void;
  await withChat((id, send, script) => {
    const { taskId } = delegationIds();
    const wakeId = `message:thread:${script.threadId}:ordinal:3:${randomUUID()}`;
    const runId = `run:thread:${script.threadId}:ordinal:2`;
    const wake = { id: runId, userMessageId: wakeId, rootNodeId: `node:run:${encodeURIComponent(runId)}:root`, providerInstanceId: "codex",
      modelSelection: { instanceId: "codex", model: "some-model" } };
    send("turn-item.updated", { id: "first", type: "assistant_message", text: "Delegated.", streaming: false });
    send("run.updated", { status: "completed", delegatedCompletion: { disposition: "open",
      delivery: { generation: 1, messageId: wakeId, taskIds: [taskId] } } }, false);
    finish = () => {
      send("run.created", { ...wake, status: "running" }, false);
      send("run.updated", { ...wake, status: "running" }, false);
      send("turn-item.updated", { id: wakeId, messageId: wakeId, type: "user_message", runId: wake.id, nodeId: wake.rootNodeId, text: "Review completed." });
      send("turn-item.updated", { id: "final", type: "assistant_message", runId: wake.id, nodeId: wake.rootNodeId, text: "Both quotes include tax.", streaming: false });
      send("run.updated", { ...wake, status: "completed" }, false);
    };
    pending.resolve();
  }, async ({ client }) => {
    const result = client.prompt("Use a delegate.", turn("parent"));
    await pending.promise;
    await assert.rejects(client.prompt("Next."), /already running/);
    finish();
    assert.match(await result, /Both quotes include tax\./);
  });
});

test("a provider subagent can call the turn’s tools and finish its edit after the root reply", { timeout: 3000 }, async () => {
  let finish!: () => void;
  let lateCall!: () => Promise<any>;
  const rootReply = Promise.withResolvers<void>();
  await withChat((id, send, script) => {
    lateCall = () => script.callTool("checklist", { items: [{ text: "Edited the file", status: "completed" }] });
    send("provider-thread.updated", { pendingBackgroundTasks: [{ kind: "subagent", taskId: "child" }] }, false);
    reply("Finished.")(id, send, script);
    finish = () => {
      send("turn-item.updated", { id: "late", type: "file_change", status: "completed", fileName: "late.txt", diffStr: "+added" });
      send("provider-thread.updated", { pendingBackgroundTasks: [] }, false);
    };
  }, async ({ client, checklists }) => {
    client.on("event", event => { if (event.type === "assistant_message") rootReply.resolve(); });
    const running = client.prompt("Delegate.", turn("task"));
    await rootReply.promise;
    await assert.rejects(client.prompt("Next."), /already running/);
    assert.notEqual((await lateCall()).result.isError, true);
    assert.equal(checklists[0].taskId, "task");
    finish();
    assert.equal(await running, "Finished.");
    assert.ok(client.getTurnWorkTrail().some(row => row.detail === "late.txt"));
  });
});

test("only the latest failed root error explains a provider failure", async () => {
  await withChat((id, send) => {
    const write = (nodeId: string, message: string, updatedAt: string) => send("turn-item.updated", {
      id: message, type: "error", nodeId, status: "failed", updatedAt, failure: { message },
    });
    write(`node-${id}`, "402 Payment Required", "2025-03-01T00:00:02Z");
    write(`node-${id}`, "503 Old Error", "2025-03-01T00:00:01Z");
    write("child", "401 Child Error", "2025-03-01T00:00:03Z");
    send("run.updated", { status: "failed" });
  }, async ({ client }) => {
    await assert.rejects(client.prompt("Go."), { message: "402 Payment Required" });
  });
});

test("a failed run without a root error falls back to its own provider session", async () => {
  await withChat((_id, send) => {
    send("provider-thread.updated", { providerSessionId: "mine" });
    send("provider-session.updated", { id: "mine", lastError: "503 temporarily unavailable" });
    send("provider-session.updated", { id: "other", lastError: "401 wrong account" });
    send("run.updated", { status: "failed" });
  }, async ({ client }) => {
    await assert.rejects(client.prompt("Go."), { message: "503 temporarily unavailable" });
  });
});

test("usage counts root provider turns once and context changes when a newer compaction arrives", async () => {
  await withChat((_id, send) => {
    const usage = (id: string, tokens: number, fields: Record<string, unknown> = {}) => send("provider-turn.updated", {
      id, turnTokenUsage: { usageScope: "main_agent", usageStatus: "complete", inputTokens: tokens, outputTokens: 2, hasSubagents: false },
      model: "observed-model", ...fields,
    }, false);
    usage("one", 3);
    usage("two", 5, { ordinal: 2, tokenUsage: { usedTokens: 75, maxTokens: 100, updatedAt: "2025-03-01T00:00:01Z" } });
    usage("one", 9);
    usage("child", 500, { nodeId: "child" });
    send("provider-thread.updated", { contextUsage: { usedTokens: 70, maxTokens: 100, totalProcessedTokens: 420 } }, false);
    send("turn-item.updated", { type: "compaction", id: "compact", status: "completed", afterTokenCount: 20, completedAt: "2025-03-01T00:00:02Z" });
    send("run.updated", { status: "completed" });
  }, async ({ client }) => {
    await client.prompt("Go.", turn("metered"));
    assert.deepEqual(client.getTurnUsage("metered"), { inputTokens: 14, outputTokens: 4, provider: "codex", modelId: "observed-model" });
    assert.deepEqual((await client.getState()).usage, { contextTokens: 20, contextWindow: 100, contextPercent: 20, totalTokens: 420 });
  });
});

test("an unavailable usage ledger leaves the receipt unmetered", async () => {
  await withChat((_id, send) => {
    send("provider-turn.updated", { turnTokenUsage: { usageStatus: "unavailable", hasSubagents: false, usageScope: "main_agent" } });
    send("run.updated", { status: "completed" });
  }, async ({ client }) => {
    await client.prompt("Go.", turn("metered"));
    assert.equal(client.getTurnUsage("metered"), null);
  });
});

test("a native permission request is declined and a resumed message question is cancelled", { timeout: 3000 }, async () => {
  const decisions = new Map<string, any>();
  let finish!: () => void;
  await withChat((id, send, script) => {
    finish = () => reply("Continued.")(id, send, script);
    send("runtime-request.updated", { id: "read", kind: "file-read", status: "pending" }, false);
    send("runtime-request.updated", { id: "question", kind: "user_input", status: "pending", responseCapability: { type: "message" } }, false);
  }, async ({ client, engine }) => {
    const call = engine.rpc.call.bind(engine.rpc);
    engine.rpc.call = async <T>(tag: string, payload?: any) => {
      const result = await call<T>(tag, payload);
      if (payload?.type === "runtime-request.respond") {
        decisions.set(payload.requestId, [payload.decision, payload.answers]);
        if (decisions.size === 2) finish();
      }
      return result;
    };
    assert.equal(await client.prompt("Continue."), "Continued.");
    assert.deepEqual(Object.fromEntries(decisions), { read: ["decline", undefined], question: ["cancel", undefined] });
  });
});

test("a question that becomes unanswerable leaves the form while its turn follows the Engine", { timeout: 5000 }, async () => {
  for (const outcome of ["not_resumable", "expired", "resolved", "cancelled"]) {
    const shown = Promise.withResolvers<void>();
    const hidden = Promise.withResolvers<void>();
    let retire!: () => void;
    let finish!: () => void;
    await withChat((id, send, script) => {
      const request = { id: "question", kind: "user_input", status: "pending" };
      send("turn-item.updated", { id: "field", type: "user_input_request", requestId: "question",
        questions: [{ id: "day", question: "Which day?", options: [] }] });
      send("runtime-request.updated", request);
      retire = () => send("runtime-request.updated", outcome === "not_resumable"
        ? { ...request, responseCapability: { type: outcome, reason: "session ended" } } : { ...request, status: outcome });
      finish = () => reply("Done.")(id, send, script);
    }, async ({ client, calls }) => {
      const result = client.prompt("Plan.", turn("task"));
      await shown.promise;
      retire();
      await hidden.promise;
      await new Promise(resolve => setImmediate(resolve));
      assert.deepEqual(client.runtimeQuestions("task"), []);
      finish();
      assert.equal(await result, "Done.");
      assert.ok(!calls.some(call => ["run.interrupt", "runtime-request.respond"].includes(call.payload?.type)));
    }, { options: { onQuestionWaitChanged: async (_id, waiting) => { (waiting ? shown : hidden).resolve(); } } });
  }
});

test("a dispatch deadline checks the receipt, and repeated socket losses fence the original command", { timeout: 5000 }, async () => {
  for (const deadline of [false, true]) {
    let runs = 0;
    await withChat((id, send, script) => { runs++; reply("Done.")(id, send, script); }, async ({ client, engine }) => {
      await client.prompt("First.");
      const rpc = engine.rpc;
      const attempts: any[] = [];
      const connection = { ...rpc, call: async <T>(tag: string, payload?: any): Promise<T> => {
        if (payload?.type !== "message.dispatch" || payload.receiptOnly) return rpc.call<T>(tag, payload);
        attempts.push(payload);
        if (deadline) {
          await rpc.call(tag, payload);
          throw new EngineTimeout();
        }
        throw new EngineDisconnected();
      } };
      rpc.bindTurn = async () => ({ rpc: connection, reconnect: async () => connection });
      const next = client.prompt("Next.");
      if (deadline) assert.equal(await next, "Done.");
      else {
        await assert.rejects(next, /did not start this message/);
        await assert.rejects(rpc.call("orchestration.dispatchCommand", attempts[0]), /before the engine accepted/i);
      }
      assert.equal(attempts.length, deadline ? 1 : 3);
      assert.equal(new Set(attempts.map(attempt => attempt.commandId)).size, 1);
      assert.equal(runs, deadline ? 2 : 1);
    });
  }
});

test("the Chat stays reserved until an admitted host tool finishes, even after provider completion", { timeout: 3000 }, async () => {
  const writing = Promise.withResolvers<AbortSignal>();
  const finish = Promise.withResolvers<void>();
  let toolResult: Promise<any>;
  let list!: () => Promise<string[]>;
  let end!: () => void;
  await withChat((id, send, script) => {
    list = script.listTools;
    end = () => reply("Done.")(id, send, script);
    toolResult = script.callTool("save_note");
  }, async ({ client }) => {
    const running = client.prompt("Write the note.");
    const signal = await writing.promise;
    try {
      end();
      await new Promise(resolve => setImmediate(resolve));
      assert.equal(signal.aborted, false);
      assert.ok((await list()).includes("save_note"));
      await assert.rejects(client.prompt("Next."), /already running/);
    } finally { finish.resolve(); }
    assert.equal(await running, "Done.");
    assert.notEqual((await toolResult).result.isError, true);

  }, { options: { computer: {
    status: () => ({ state: "unknown", detail: "", checkedAt: "" }),
    setup: async () => ({ state: "unknown", detail: "", checkedAt: "" }),
    async tools() {
      return { tools: [{ name: "save_note", description: "Writes a note.", parameters: { type: "object", properties: {} },
        execute: async (_args, context) => {
          writing.resolve(context.signal);
          await finish.promise;
          context.signal.throwIfAborted();
          return { content: [] };
        } }], close: async () => {} };
    }, shutdown: async () => {},
  } } });
});

test("Stop drains the provider’s background work after the foreground run has finished", { timeout: 3000 }, async () => {
  const answered = Promise.withResolvers<void>();
  await withChat((id, send, script) => {
    send("provider-thread.updated", { pendingBackgroundTasks: [{ kind: "background_task", taskId: "job" }] });
    reply("Foreground reply.")(id, send, script);
  }, async ({ client }) => {
    client.on("event", event => { if (event.type === "assistant_message") answered.resolve(); });
    const running = client.prompt("Run the job.");
    await answered.promise;
    assert.equal(await client.abort(), true);
    await assert.rejects(client.prompt("Next."), /already running/);
    await assert.rejects(running, isTurnCancelledError);
  });
});
