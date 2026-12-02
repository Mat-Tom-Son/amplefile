import { optedInSearch } from "./support/search-preferences.js";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, rename, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";

import { presentAgentRecallResult } from "../src/local/agent/amplefile-agent-recall-tool.js";
import { appendMessage, conversationsDir, createConversation } from "../src/local/agent/chat-store.js";
import { ampleFileAgentIndexScope, createAmpleFileAgentRecallToolHost, forgetAmpleFileAgentChatInIndex, scheduleAmpleFileAgentChatIndex } from "../src/local/api/recall.js";
import type { LocalApiState } from "../src/local/api/state.js";
import { executeAmpleFileCliActRequest } from "../src/local/cli/act-commands.js";
import { createAmpleFileCliActRequest } from "../src/local/cli/act-protocol.js";
import { type ConnectedFolderIndexEmbedder, type EmbedderInput } from "../src/local/index/embedder.js";
import { ConnectedFolderIndexService, type IndexedConnectedFolder } from "../src/local/index/indexer.js";
import { readConnectedFolderIndexCoverage } from "../src/local/index/recall.js";
import { connectedFolderIndexFile } from "../src/local/index/store.js";
import { startLocalApi } from "../src/local/server.js";
import { ampleFileAgentRoot, configureAmpleFileStateRoot } from "../src/local/state-paths.js";

/** Words-only embedder with a controllable delay: embedding prose (a `group` input) waits `delayMs`. */
function slowEmbedder(delayMs: number): ConnectedFolderIndexEmbedder {
  return {
    id: "test-slow", dimension: 4, available: () => true,
    async embed(inputs: EmbedderInput[]) {
      if (delayMs) await new Promise((done) => setTimeout(done, delayMs));
      return inputs.map(() => null);
    },
    async close() {},
  };
}

async function chat(root: string, title: string, ...lines: Array<["user" | "assistant", string]>): Promise<string> {
  const created = await createConversation(root, title);
  for (const [role, content] of lines) await appendMessage(root, created.id, { id: randomUUID(), role, content, createdAt: new Date().toISOString() });
  return created.id;
}

async function until(condition: () => boolean, what: string): Promise<void> {
  for (let attempt = 0; attempt < 300; attempt++) {
    if (condition()) return;
    await new Promise((done) => setTimeout(done, 25));
  }
  assert.fail(`Timed out waiting for ${what}.`);
}

test("a deleted Agent Chat's text is never returned while the indexer is busy, and leaves the disk with the delete", async (t) => {
  const base = await mkdtemp(join(tmpdir(), "amplefile-agent-recall-busy-"));
  t.after(() => rm(base, { recursive: true, force: true }));
  configureAmpleFileStateRoot(join(base, "state"));
  const root = ampleFileAgentRoot();
  const secret = await chat(root, "Secret plan", ["user", "The zanzibar merger password is hunter-two and nobody may know."]);
  const current = await chat(root, "In progress", ["user", "What about the zanzibar merger?"]);
  await chat(root, "Other", ["user", "Banana bread recipe."]);
  const big = join(base, "Big");
  await mkdir(big, { recursive: true });
  await writeFile(join(big, "a.md"), "Some prose to embed slowly in this folder.\n");
  const scope = ampleFileAgentIndexScope();
  const folders = new Map<string, IndexedConnectedFolder>([[scope.id, scope], ["big", { id: "big", connectedFolderRoot: big }]]);
  // Embedding takes a while, so the one indexer stays busy with "big" while the Chat is deleted.
  const embedder = slowEmbedder(0);
  let delay = 0;
  const index = new ConnectedFolderIndexService({
    preferences: optedInSearch(folders.keys()),
    embedder: { ...embedder, embed: async (inputs: EmbedderInput[], signal?: AbortSignal) => { if (delay) await new Promise((done) => setTimeout(done, delay)); return embedder.embed(inputs, signal); } },
    resolve: async (id) => folders.get(id) ?? null, delays: { changedMs: 5_000 },
  });
  t.after(() => index.close());
  const state = { connectedFolderIndex: index } as unknown as LocalApiState;
  const host = createAmpleFileAgentRecallToolHost(state, current);
  const ask = async () => presentAgentRecallResult({ scope: "my-chats", query: "zanzibar merger" }, await host.recall({ scope: "my-chats", query: "zanzibar merger", limit: 8 }));
  await index.sync(scope);
  const before = await ask();
  assert.deepEqual(before.hits?.map((hit) => hit.chat), ["Secret plan"], "the Chat in progress is left out by default");
  assert.match(before.coverage, /The Chat you are in is left out/);
  assert.match(before.coverage, /3 messages indexed, up to date\./);

  // Delete as the route does: the transcript moves away. The indexer is busy with another folder.
  await rename(join(conversationsDir(root), `${secret}.jsonl`), join(base, "recently-deleted.jsonl"));
  delay = 4_000;
  void index.sync(folders.get("big")!);
  await new Promise((done) => setTimeout(done, 50));
  const busy = await ask();
  assert.deepEqual(busy.hits, [], "a Chat whose transcript is gone is never returned, whatever the index still holds");
  assert.doesNotMatch(busy.coverage, /up to date/, "never 'up to date' while a sync is running, queued or due");
  assert.match(busy.coverage, /catching up now/);
  assert.ok(index.status(scope).scheduled || index.status(scope).running, "a missed removal is rescheduled");

  // The delete itself takes the Chat's rows and text off the disk, without waiting for any sync.
  const messages = () => readConnectedFolderIndexCoverage(scope.connectedFolderRoot, embedder, false).chatMessages;
  assert.equal(messages(), 3);
  await forgetAmpleFileAgentChatInIndex(secret);
  assert.equal(messages(), 2);
  const grep = await index.recall(scope, "hunter two password", { kinds: ["chats"], refresh: "background" });
  assert.deepEqual(grep.hits, []);
});

test("a Worker's recall and Best Matches never return a Chat whose transcript is gone", async (t) => {
  const base = await mkdtemp(join(tmpdir(), "amplefile-recall-worker-chat-"));
  t.after(() => rm(base, { recursive: true, force: true }));
  configureAmpleFileStateRoot(join(base, "state"));
  const folderRoot = join(base, "Studio");
  await mkdir(folderRoot, { recursive: true });
  const id = await chat(folderRoot, "Contracts", ["user", "The renewal contract is still unsigned."]);
  const folder: IndexedConnectedFolder = { id: "studio", connectedFolderRoot: folderRoot };
  const index = new ConnectedFolderIndexService({ preferences: optedInSearch([folder.id]), embedder: slowEmbedder(0), resolve: async () => folder, delays: { changedMs: 60_000, shownMs: 60_000 } });
  t.after(() => index.close());
  await index.sync(folder);
  const found = await index.recall(folder, "renewal contract", { refresh: "background" });
  assert.equal(found.hits.length, 1);
  await rm(join(conversationsDir(folderRoot), `${id}.jsonl`));
  const after = await index.recall(folder, "renewal contract", { refresh: "background" });
  assert.deepEqual(after.hits, [], "a deleted Worker Chat is not returned, not even as fresh:false");
  assert.equal(index.status(folder).scheduled, true, "the folder is asked to sync again");
});

test("gone Chats ranked first take no place: the search gathers past them to the live answer", async (t) => {
  const base = await mkdtemp(join(tmpdir(), "amplefile-recall-gone-topup-"));
  t.after(() => rm(base, { recursive: true, force: true }));
  configureAmpleFileStateRoot(join(base, "state"));
  const folderRoot = join(base, "Studio");
  await mkdir(folderRoot, { recursive: true });
  const gone: string[] = [];
  for (let index = 0; index < 5; index++) gone.push(await chat(folderRoot, `Contracts ${index}`, ["user", `The renewal contract number ${index} is still unsigned.`]));
  const live = await chat(folderRoot, "Later", ["user", "The renewal came through at last."]);
  const folder: IndexedConnectedFolder = { id: "studio", connectedFolderRoot: folderRoot };
  const index = new ConnectedFolderIndexService({ preferences: optedInSearch([folder.id]), embedder: slowEmbedder(0), resolve: async () => folder, delays: { changedMs: 60_000, shownMs: 60_000 } });
  t.after(() => index.close());
  await index.sync(folder);
  const before = await index.recall(folder, "renewal contract", { refresh: "background", limit: 1 });
  assert.notEqual(before.hits[0]?.source === "chat" ? before.hits[0].conversationId : null, live, "the live Chat ranks below the others");
  for (const id of gone) await rm(join(conversationsDir(folderRoot), `${id}.jsonl`));
  const after = await index.recall(folder, "renewal contract", { refresh: "background", limit: 1 });
  assert.deepEqual(after.hits.map((hit) => hit.source === "chat" ? hit.conversationId : hit.path), [live]);
});

test("indexing is best-effort: a failing index never fails a delete or a restore", async () => {
  const failing = { connectedFolderIndex: { status() { throw new Error("The index database is unreadable."); }, schedule() { throw new Error("no"); } } } as unknown as LocalApiState;
  scheduleAmpleFileAgentChatIndex(failing, "now");
  scheduleAmpleFileAgentChatIndex(failing);
  scheduleAmpleFileAgentChatIndex({} as LocalApiState, "now");
  const base = await mkdtemp(join(tmpdir(), "amplefile-agent-recall-failing-"));
  try {
    configureAmpleFileStateRoot(join(base, "state"));
    const file = connectedFolderIndexFile(ampleFileAgentIndexScope().connectedFolderRoot);
    await mkdir(dirname(file), { recursive: true });
    await writeFile(file, "not a database");
    await forgetAmpleFileAgentChatInIndex("chat-none");
  } finally {
    await rm(base, { recursive: true, force: true });
  }
});

test("through the API: the Agent session has recall, its index catches up at startup and after a turn, and a hit can be read", async (t) => {
  const base = await mkdtemp(join(tmpdir(), "amplefile-agent-recall-api-"));
  const stateBase = join(base, "state");
  configureAmpleFileStateRoot(stateBase);
  const toolsOut = join(base, "tools.json");
  await mkdir(join(base, "agent", "extensions"), { recursive: true });
  await writeFile(join(base, "agent", "extensions", "tools.ts"), `import { writeFileSync } from "node:fs";
export default function (pi) {
  pi.registerCommand("tools", {
    description: "List the tools this session has",
    handler: async () => { writeFileSync(${JSON.stringify(toolsOut)}, JSON.stringify(pi.getAllTools().map((tool) => tool.name))); },
  });
}\n`, "utf8");
  const root = ampleFileAgentRoot();
  const planning = await chat(root, "Planning", ["user", "Should we chase the renewal?"], ["assistant", "Yes, chase the renewal on Friday."]);
  const gone = await chat(root, "Gone", ["user", "Sunday note about the offsite."]);
  const scope = ampleFileAgentIndexScope();
  const embedder = slowEmbedder(0);
  const own = new ConnectedFolderIndexService({ embedder, resolve: async () => scope });
  await own.sync(scope);
  await own.close();
  const messages = () => readConnectedFolderIndexCoverage(scope.connectedFolderRoot, embedder, false).chatMessages!;
  assert.equal(messages(), 3);
  // A Chat removed while the app was not running leaves the index at startup.
  await rm(join(conversationsDir(root), `${gone}.jsonl`));
  const api = await startLocalApi({
    port: 0, stateBase, connectedFolderBase: join(base, "content"), loadEnv: false,
    piRuntimeProvider: { async resolveRuntime() { return { agentDir: join(base, "agent") }; } },
    connectedFolderIndex: { embedder: slowEmbedder(0), extract: { pdf: null }, delays: { shownMs: 60_000, changedMs: 25, turnMs: 25, retryMs: 60_000 } },
  });
  t.after(async () => { await api.close(); await rm(base, { recursive: true, force: true }); });
  await until(() => messages() === 2, "the startup sync to drop the removed Chat");

  // The real Agent session built by the API has the Agent's recall.
  await api.actFacade.agentSend({ content: "/tools", newConversation: true });
  await until(() => existsSync(toolsOut), "the Agent's session to list its tools");
  const { readFile } = await import("node:fs/promises");
  const tools = JSON.parse(await readFile(toolsOut, "utf8")) as string[];
  assert.ok(tools.includes("recall"), "the AmpleFile Agent's session through the API has recall");
  // Its turn added a Chat, indexed shortly after the turn settles, with no search asked for.
  await until(() => messages() >= 3, "the turn's messages to be indexed");

  // End to end: the commands the instructions teach read a Chat's last n messages.
  const token = "act-token-for-agent-recall-tests-0123456789";
  const receipts = {
    append: () => Promise.resolve(true),
    hasAccepted: () => Promise.resolve(false),
    lookup: () => Promise.resolve({ accepted: null, settled: null, rejected: null, journalSince: null }),
  };
  const run = (argv: string[]) => executeAmpleFileCliActRequest(
    createAmpleFileCliActRequest({ id: randomUUID(), argv, cwd: base, actToken: token }),
    { version: "0.0.0", getActFacade: () => ({ facade: api.actFacade, token }), receipts },
  );
  const mine = await run(["agent", "result", "--conversation", planning, "--messages", "1", "--json"]);
  assert.equal(mine.exitCode, 0, mine.stderr);
  const mineData = (JSON.parse(mine.stdout) as { data: { total: number; messages: Array<{ content: string }> } }).data;
  assert.equal(mineData.total, 2);
  assert.deepEqual(mineData.messages.map((message) => message.content), ["Yes, chase the renewal on Friday."], "the last n messages, not the ones around a hit");
  const workerRoot = join(base, "Kitchen");
  await mkdir(workerRoot, { recursive: true });
  const kitchen = (await api.actFacade.registerConnectedFolder({ connectedFolderRoot: workerRoot })).connectedFolder;
  const workerChat = await chat(workerRoot, "Recipes", ["user", "Banana bread?"], ["assistant", "Flour, then bake."]);
  const worker = await run(["chat", "result", "--connected-folder", kitchen.id, "--conversation", workerChat, "--messages", "1", "--json"]);
  assert.equal(worker.exitCode, 0, worker.stderr);
  const workerData = (JSON.parse(worker.stdout) as { data: { total: number; messages: Array<{ content: string }> } }).data;
  assert.equal(workerData.total, 2);
  assert.deepEqual(workerData.messages.map((message) => message.content), ["Flour, then bake."]);
});
