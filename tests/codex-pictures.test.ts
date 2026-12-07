/**
 * generate_image on a Chat that is not on Codex, with no API key: the picture
 * comes from a delegated child Chat on Codex, recorded under the asking turn.
 * The engine is faked; the child's run is played through its parent's stream.
 */
import assert from "node:assert/strict";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { deflateSync } from "node:zlib";

import type { ChildAdmission } from "../src/local/engine/delegated-tasks.js";
import { EngineConversationClient, engineThreadId, type EngineChats } from "../src/local/engine/engine-conversation-client.js";
import { startHostToolServer } from "../src/local/engine/host-tools.js";
import { fakeEngine, reply, type SendFrame } from "./support/engine.js";
import { memoryImageKeys } from "./support/image-providers.js";

function png(): Buffer {
  const crcTable = Array.from({ length: 256 }, (_, n) => {
    let c = n;
    for (let k = 0; k < 8; k += 1) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    return c >>> 0;
  });
  const crc = (bytes: Buffer) => {
    let c = 0xffffffff;
    for (const byte of bytes) c = crcTable[(c ^ byte) & 0xff]! ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  };
  const chunk = (type: string, data: Buffer) => {
    const body = Buffer.concat([Buffer.from(type, "latin1"), data]);
    const length = Buffer.alloc(4); length.writeUInt32BE(data.length);
    const sum = Buffer.alloc(4); sum.writeUInt32BE(crc(body));
    return Buffer.concat([length, body, sum]);
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(3, 0); header.writeUInt32BE(2, 4);
  header[8] = 8; header[9] = 2;
  const rows = Buffer.concat(Array.from({ length: 2 }, () => Buffer.from([0, 1, 2, 3, 1, 2, 3, 1, 2, 3])));
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", header), chunk("IDAT", deflateSync(rows)), chunk("IEND", Buffer.alloc(0))]);
}

const providers = { providers: [
  { instanceId: "claudeAgent", installed: true, status: "ready", auth: { status: "authenticated" }, models: [{ slug: "claude-model" }] },
  { instanceId: "codex", installed: true, status: "ready", auth: { status: "authenticated" }, models: [{ slug: "gpt-codex" }] },
] };

type ChildEnd = { status: "completed" | "failed" | "never"; result?: string };

/**
 * One Chat on `harness` whose first turn calls generate_image with `args`. The fake
 * engine admits the delegated child through the Chat's own `delegation/reserve`,
 * then ends it as `end` says.
 */
async function pictureTurn(harness: string, args: Record<string, unknown>, end: ChildEnd,
  body: (chat: { client: EngineConversationClient; folder: string; tool: Promise<any>; picture: string; requests: any[]; reserved: Array<{ parent: string; child: ChildAdmission }>;
    observed: Array<{ taskId: string; status: string }>; dispatched: () => any[]; childTools: () => Promise<string[]>; stored: Buffer[] }) => Promise<void>) {
  const folder = await mkdtemp(join(tmpdir(), "amplefile-codex-picture-"));
  const picture = join(folder, "..", `codex-picture-${process.pid}-${Date.now()}.png`);
  await writeFile(picture, png());
  await writeFile(join(folder, "style.png"), png());
  let parentThread = "";
  let parentMessage = "";
  let childThread = "";
  const tools = await startHostToolServer(async id => id === childThread ? { threadId: parentThread, messageId: parentMessage } : undefined);
  const toolResult = Promise.withResolvers<any>();
  let sendParent: SendFrame | undefined;
  const { rpc, calls } = fakeEngine((messageId, send, turn) => {
    parentThread = turn.threadId;
    parentMessage = messageId;
    sendParent = send;
    void (async () => {
      const answer = await turn.callTool("generate_image", args);
      toolResult.resolve(answer);
      reply("Here it is.")(messageId, send, turn);
    })();
  }, { "server.getConfig": providers }, undefined, tools);
  const requests: any[] = [];
  let child: any;
  const call = rpc.call.bind(rpc);
  rpc.call = async <T>(tag: string, payload?: any): Promise<T> => {
    if (tag === "orchestration.dispatchCommand" && payload.type === "delegated_task.request") {
      requests.push(payload);
      const taskId = "node:delegated-task:" + encodeURIComponent(payload.commandId);
      childThread = "thread:delegated-task:" + encodeURIComponent(payload.commandId);
      // The Engine admits the child through its owning Chat before it commits anything.
      const admitted = await (await fetch(tools.url, { method: "POST", headers: { authorization: `Bearer ${tools.token}`, "x-amplefile-thread": payload.parentThreadId },
        body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "delegation/reserve", params: { parentMessageId: parentMessage, taskId, parentThreadId: payload.parentThreadId,
          threadId: childThread, title: payload.title, harness: payload.modelSelection.instanceId, model: payload.modelSelection.model, assignment: payload.task } }) })).json() as any;
      if (!admitted.result?.recorded) throw new Error(admitted.error?.message ?? "Not admitted.");
      child = { id: taskId, threadId: payload.parentThreadId, childThreadId: childThread, origin: "app_owned", title: payload.title,
        providerInstanceId: "codex", model: payload.modelSelection.model, status: "running", runId: payload.parentRunId };
      sendParent!("subagent.updated", child);
      if (end.status !== "never") {
        setTimeout(() => sendParent!("subagent.updated", { ...child, status: end.status, result: end.result ?? null, completedAt: new Date().toISOString() }), 120);
      }
      return {} as T;
    }
    if (tag === "orchestration.dispatchCommand" && payload.type === "subagent.stop") {
      sendParent!("subagent.updated", { ...child, status: "cancelled" });
      return {} as T;
    }
    if (tag === "orchestration.getThreadProjection" && childThread && payload.threadId === childThread) {
      return { thread: { id: childThread, lineage: { parentThreadId: parentThread, relationshipToParent: "subagent" } }, runs: [], providerTurns: [], subagents: [], runtimeRequests: [],
        turnItems: [{ id: "picture-step", type: "dynamic_tool", toolName: "image_gen.imagegen", status: "completed", input: {}, outputOmitted: true }] } as T;
    }
    if (tag === "orchestration.getTurnItem" && payload.threadId === childThread) return { item: { output: { savedPath: picture } } } as T;
    return call(tag, payload);
  };
  const engine: EngineChats = { rpc, tools, harness: { id: harness, model: harness === "codex" ? "gpt-codex" : "claude-model" } };
  const reserved: Array<{ parent: string; child: ChildAdmission }> = [];
  const observed: Array<{ taskId: string; status: string }> = [];
  const stored: Buffer[] = [];
  const client = new EngineConversationClient("chat-1", folder, engine, {
    imageKeys: memoryImageKeys(),
    imageStore: { save: async (bytes, mimeType, name) => { stored.push(bytes); return { id: "picture-1", name, file: join(folder, "..", name) }; } },
    delegations: {
      canRun: () => true,
      reserve: async (parent, admission) => { reserved.push({ parent, child: admission }); return "local-child-1"; },
      observe: async (taskId, status) => { observed.push({ taskId, status }); },
    },
  });
  try {
    await body({ client, folder, tool: toolResult.promise, picture, requests, reserved, observed, stored,
      dispatched: () => calls.filter(entry => entry.tag === "orchestration.dispatchCommand").map(entry => entry.payload),
      childTools: async () => ((await (await fetch(tools.url, { method: "POST", headers: { authorization: `Bearer ${tools.token}`, "x-amplefile-thread": childThread },
        body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/list" }) })).json()) as any).result.tools.map((tool: { name: string }) => tool.name) });
  } finally {
    await client.stop();
    await tools.close();
    await rm(picture, { force: true });
    await rm(folder, { recursive: true, force: true });
  }
}

const text = (answer: any) => answer.result.content.map((part: { text?: string }) => part.text ?? "").join("");

test("a Chat on Claude Code with no key gets its picture from a Codex child recorded under its turn", async () => {
  await pictureTurn("claudeAgent", { prompt: "A teal paper boat at dawn, no text", path: "Boats/boat.png", shape: "wide", references: ["style.png"] }, { status: "completed", result: "A teal paper boat." },
    async ({ client, folder, tool, requests, reserved, observed, dispatched, childTools, stored }) => {
      const finished = client.prompt("Make a boat picture.", { connectedFolderTurn: { taskId: "task-1" } as any });
      const answer = await tool;
      assert.equal(answer.result.isError, undefined, text(answer));
      assert.match(text(answer), /^Made the image \(3×2\) with Codex \(codex\)\. It shows in the Chat\. Saved it to Boats\/boat\.png in this folder\.$/);
      assert.equal(await finished, "Here it is.");

      const [request] = requests;
      assert.equal(requests.length, 1);
      assert.equal(request.parentThreadId, engineThreadId(folder, "chat-1"));
      assert.deepEqual(request.modelSelection, { instanceId: "codex", model: "gpt-codex" });
      assert.equal(request.completionWake, "settled_only");
      assert.equal(request.parentNodeId, `node-${request.parentRunId.slice(4)}`, "the child hangs from the asking run's root node");
      assert.match(request.task, /Make exactly one picture with your image tool/);
      assert.match(request.task, /Shape: wide/);
      assert.match(request.task, /- \/.*\/style\.png\n/);
      assert.match(request.task, /<description>\nA teal paper boat at dawn, no text\n<\/description>$/);

      assert.deepEqual(reserved.map(entry => [entry.parent, entry.child.harness, entry.child.title]), [["task-1", "codex", "Picture"]], "the child is recorded under the asking turn before it starts");
      assert.equal(observed.at(-1)?.status, "completed");
      assert.ok(dispatched().some(command => command.type === "delegated_task.completion-delivery.acknowledge"), "the tool took the result, so no wake is owed");
      assert.deepEqual(await childTools(), [], "the picture child is offered no AmpleFile tools");
      assert.deepEqual(await readFile(join(folder, "Boats", "boat.png")), png());
      assert.equal(stored.length, 1, "the picture is kept for the Chat to show");
    });
});

test("Stop on the asking Chat stops the Codex child and settles its record", async () => {
  await pictureTurn("claudeAgent", { prompt: "A lighthouse" }, { status: "never" }, async ({ client, requests, observed, dispatched }) => {
    const finished = client.prompt("Make a lighthouse.", { connectedFolderTurn: { taskId: "task-1" } as any });
    for (let i = 0; i < 200 && !requests.length; i++) await delay(10);
    assert.equal(requests.length, 1);
    await delay(50);
    await client.abort();
    await assert.rejects(finished, (error: Error) => error.name === "TurnCancelledError");
    const stops = dispatched().filter(command => command.type === "thread.stop" || command.type === "subagent.stop");
    assert.ok(stops.length > 0, "Stop reaches the child");
    assert.ok(observed.length > 0 && observed.every(entry => entry.taskId === observed[0]!.taskId));
    assert.ok(["cancelled", "interrupted"].includes(observed.at(-1)!.status), observed.at(-1)!.status);
  });
});

test("a Codex child that fails gives the asking Chat a plain refusal and the turn goes on", async () => {
  await pictureTurn("claudeAgent", { prompt: "A map" }, { status: "failed", result: "Image generation is unavailable." }, async ({ client, tool, observed }) => {
    const finished = client.prompt("Make a map.", { connectedFolderTurn: { taskId: "task-1" } as any });
    const answer = await tool;
    assert.equal(answer.result.isError, true);
    assert.equal(text(answer), "Codex could not make the picture. Image generation is unavailable.");
    assert.equal(await finished, "Here it is.");
    assert.equal(observed.at(-1)?.status, "failed");
  });
});

test("a Chat already on Codex is told to use its own picture tool instead of a child", async () => {
  await pictureTurn("codex", { prompt: "A cat" }, { status: "completed" }, async ({ client, tool, requests }) => {
    const finished = client.prompt("Make a cat.", { connectedFolderTurn: { taskId: "task-1" } as any });
    const answer = await tool;
    assert.equal(answer.result.isError, true);
    assert.match(text(answer), /runs on Codex: make the picture with your own image tool/);
    assert.equal(await finished, "Here it is.");
    assert.equal(requests.length, 0);
  });
});
