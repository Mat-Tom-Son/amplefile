/**
 * Runs real turns through the built AmpleFile Engine the way a Chat does, and
 * checks what a person would notice: the reply streams, the harness follows the
 * Chat's instructions, calls an AmpleFile tool as the right turn, edits a file,
 * gets a title, sees an attached picture at a chosen reasoning level, reports
 * how full its context is, compacts when asked, remembers the Chat after the
 * client is rebuilt, stops when told, and a copied Chat remembers the original.
 *
 * It uses whichever harness is signed in on this Mac, spends real model usage,
 * and works in a scratch folder with its own engine home.
 *
 * Usage: npm run engine:smoke -- [pi|codex|claudeAgent]
 */
import assert from "node:assert/strict";
import { mkdtemp, readFile, realpath, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { crc32, deflateSync } from "node:zlib";
import { join } from "node:path";
import { isTurnCancelledError, type ChatTurnEvent } from "../src/local/agent/chat-turn.js";
import { startDevEngineChats } from "../src/local/engine/dev-engine.js";
import { describeChatHarness } from "../src/local/engine/engine-chats.js";
import { copyEngineConversation, EngineConversationClient } from "../src/local/engine/engine-conversation-client.js";

if (process.argv[2]) process.env.AMPLEFILE_ENGINE_HARNESS = process.argv[2];
const scratch = await realpath(await mkdtemp(join(tmpdir(), "amplefile-engine-smoke-")));
const folder = join(scratch, "folder");
await (await import("node:fs/promises")).mkdir(folder);
await writeFile(join(folder, "notes.txt"), "colour: red\n");
const engine = await startDevEngineChats(join(scratch, "engine"));
console.log(`Harness: ${await describeChatHarness(engine.chats)}`);

const checklists: Array<{ taskId: string; items: unknown }> = [];
let compactions = 0;

/** A plain red square as a PNG file's bytes. */
function redSquarePng(side = 64): Buffer {
  const chunk = (type: string, data: Buffer) => {
    const body = Buffer.concat([Buffer.from(type), data]);
    const length = Buffer.alloc(4); length.writeUInt32BE(data.length);
    const sum = Buffer.alloc(4); sum.writeUInt32BE(crc32(body));
    return Buffer.concat([length, body, sum]);
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(side, 0); header.writeUInt32BE(side, 4); header.set([8, 2, 0, 0, 0], 8);
  const row = Buffer.concat([Buffer.from([0]), Buffer.alloc(side * 3, Buffer.from([220, 20, 20]))]);
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", header), chunk("IDAT", deflateSync(Buffer.concat(Array(side).fill(row)))), chunk("IEND", Buffer.alloc(0))]);
}
function chat(conversationId: string) {
  const events: ChatTurnEvent[] = [];
  const client = new EngineConversationClient(conversationId, folder, engine.chats, {
    workerInstructions: async () => "End every reply with the exact word PINEAPPLE on its own line.",
    checklist: { set: async input => { checklists.push(input); return { items: input.items } as any; } },
    onContextCompacted: async () => { compactions += 1; },
  });
  client.on("event", event => events.push(event));
  return { client, events };
}
const turn = (taskId: string) => ({ connectedFolderTurn: { taskId } as any });
const step = (name: string) => console.log(`ok  ${name}`);

try {
  const first = chat("smoke-chat");
  const reply = await first.client.prompt("Remember the word MARMALADE. Then set your checklist to one item, \"Change the colour\", using the checklist tool. Then change the colour in notes.txt from red to blue by editing the file. Then say what you did in one sentence.", turn("task-1"));
  assert.match(reply, /PINEAPPLE/, "the Chat's instructions reached the harness");
  step("instructions followed");
  assert.equal(checklists.at(-1)?.taskId, "task-1", "the AmpleFile tool ran as this turn");
  step("AmpleFile tool called as the turn");
  assert.equal(await readFile(join(folder, "notes.txt"), "utf8"), "colour: blue\n");
  assert.ok(first.events.some(event => event.type === "tool" && (event.toolName === "edit" || event.toolName === "write" || event.toolName === "bash") && event.phase === "complete"), "the Chat showed the file work");
  step("file edited and shown");
  assert.ok(first.events.some(event => event.type === "assistant_delta"), "the reply streamed");
  assert.equal(first.events.filter(event => event.type === "assistant_message").at(-1)?.text, reply);
  assert.ok(first.events.every(event => event.turnId === "task-1"));
  assert.ok(first.client.getTurnWorkTrail().some(entry => entry.toolName === "checklist"), "the saved trail names the AmpleFile tool by its own name");
  step("reply streamed, trail saved");

  const title = await first.client.generateConversationTitle();
  assert.ok(title && title !== "smoke-chat", "the engine titled the Chat");
  step(`titled "${title}"`);

  const before = await first.client.getState();
  if (before.thinkingLevels.length > 1) {
    const level = before.thinkingLevels.find(candidate => candidate !== before.thinkingLevel)!;
    assert.equal((await first.client.setThinkingLevel(level)).level, level);
    step(`reasoning levels ${before.thinkingLevels.join(", ")}; now ${level}`);
  } else {
    step("this model offers no reasoning levels");
  }
  const picture = redSquarePng();
  const seen = await first.client.prompt("What colour is the attached picture? Answer with one word.", {
    ...turn("task-picture"),
    loadContextAttachments: async () => [{
      sourcePath: "square.png", sourceFileName: "square.png", sourceSizeBytes: picture.length, mode: "image", includedInPrompt: true, reason: null,
      estimatedTokens: 300, budgetTokens: 10_000, provenance: [], warnings: [], userLabel: "square.png", detail: "Picture.", text: null,
      image: { data: picture.toString("base64"), mimeType: "image/png", width: 64, height: 64, originalWidth: 64, originalHeight: 64 },
    }],
  });
  assert.match(seen, /red/i, "the harness saw the attached picture");
  step("attached picture seen");

  const full = (await first.client.getState()).usage;
  assert.ok(full.contextTokens && full.contextWindow, "the harness reported its context use");
  assert.ok(first.events.some(event => event.type === "runtime"));
  step(`context meter ${full.contextTokens} of ${full.contextWindow}`);

  // Pi declines to compact a session this short, and says so.
  const declined = await first.client.compact().then(() => null, error => String(error.message));
  if (declined) {
    assert.match(declined, /Nothing to compact/);
    step(`compaction declined by the harness: ${declined}`);
  } else {
    assert.equal(compactions, 1, "the Chat was told it compacted");
    step(`compacted by hand; context now ${(await first.client.getState()).usage.contextTokens}`);
  }
  await first.client.stop();

  const again = chat("smoke-chat");
  assert.match(await again.client.prompt("Which word did I ask you to remember? Answer with the word.", turn("task-2")), /MARMALADE/);
  step("a rebuilt client continues the same session");

  const stopping = again.client.prompt("Write the numbers from one to six hundred as English words, one per line. Do not use any tool and do not shorten the list.", turn("task-3"));
  await new Promise(resolve => setTimeout(resolve, 6_000));
  const asked = Date.now();
  assert.equal(await again.client.abort(), true);
  await assert.rejects(stopping, isTurnCancelledError);
  assert.ok(Date.now() - asked < 2_000, "Stop ends the turn promptly");
  step("Stop");
  await new Promise(resolve => setTimeout(resolve, 4_000));
  assert.match(await again.client.prompt("Reply with just the word OK.", turn("task-4")), /OK/);
  step("the Chat works again after Stop");

  assert.equal(await copyEngineConversation(engine.chats, folder, "smoke-chat", "smoke-copy", again.client.completedRunId("task-4")!), true);
  const copy = chat("smoke-copy");
  assert.match(await copy.client.prompt("Which word did I ask you to remember earlier? Answer with the word.", turn("task-5")), /MARMALADE/);
  step("a copied Chat remembers the original");
  console.log("The engine smoke passed.");
} finally {
  await engine.stop();
  await rm(scratch, { recursive: true, force: true });
}
process.exit(0);
