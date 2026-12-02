import { optedInSearch } from "./support/search-preferences.js";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { test } from "node:test";

import { agentRecallToolParameters, parseAgentRecallToolInput } from "../src/local/agent/amplefile-agent-recall-tool.js";
import { appendMessage, createConversation } from "../src/local/agent/chat-store.js";
import { PiConversationClient } from "../src/local/agent/pi-client.js";
import { recallToolParameters } from "../src/local/agent/recall-tool.js";
import { ampleFileAgentIndexScope, createAmpleFileAgentRecallToolHost } from "../src/local/api/recall.js";
import type { LocalApiState } from "../src/local/api/state.js";
import { normalizeVector, type ConnectedFolderIndexEmbedder, type EmbedderInput } from "../src/local/index/embedder.js";
import { ConnectedFolderIndexService, type IndexedConnectedFolder } from "../src/local/index/indexer.js";
import { readConnectedFolderIndexCoverage } from "../src/local/index/recall.js";
import { connectedFolderIndexFile } from "../src/local/index/store.js";
import { isManagedWorkingCopyRoot, managedWorkingCopiesRoot } from "../src/local/managed-worktrees.js";
import { ensureAmpleFileAgentInstructions } from "../src/local/amplefile-agent-instructions.js";
import { startLocalApi } from "../src/local/server.js";
import { ampleFileAgentRoot, configureAmpleFileStateRoot } from "../src/local/state-paths.js";

/** The fake embedder the Worker's recall tests use: words map to shared concepts. */
function conceptEmbedder(): ConnectedFolderIndexEmbedder {
  const concepts: Record<string, number> = {
    contract: 0, agreement: 0, renewal: 0, lease: 0,
    unsigned: 1, signature: 1, sign: 1, signed: 1, awaiting: 1, pending: 1,
    banana: 2, bread: 2, bake: 2, oven: 2, recipe: 2, flour: 2,
    invoice: 3, budget: 3, quarterly: 3, payment: 3,
  };
  const dimension = 256;
  const direction = (seed: number) => Array.from({ length: dimension }, (_, index) => {
    const value = Math.sin((seed + 1) * 12.9898 + index * 78.233) * 43758.5453;
    return (value - Math.floor(value)) * 2 - 1;
  });
  return {
    id: "test-concepts",
    dimension,
    available: () => true,
    async embed(inputs: EmbedderInput[]) {
      return inputs.map(({ text }) => {
        const values = new Array<number>(dimension).fill(0);
        for (const word of text.toLowerCase().match(/[a-z]+/g) ?? []) {
          const concept = concepts[word];
          const basis = direction(concept !== undefined ? concept : 100 + (word.length * 7 + word.charCodeAt(0)) % 1000);
          const weight = concept !== undefined ? 3 : 0.2;
          basis.forEach((value, index) => { values[index]! += value * weight; });
        }
        const vector = normalizeVector(values);
        return vector ? { language: "en", vector } : null;
      });
    },
    async close() {},
  };
}

const quiet = { shownMs: 60_000, changedMs: 60_000, turnMs: 60_000, retryMs: 60_000 };

async function writeRole(root: string, purpose: string): Promise<void> {
  await mkdir(join(root, ".amplefile"), { recursive: true });
  await writeFile(join(root, ".amplefile", "role.json"), JSON.stringify({ version: 1, purpose, updatedAt: "2026-11-27T10:00:00.000Z" }), "utf8");
}

async function agentChat(title: string, ...lines: Array<[("user" | "assistant"), string]>): Promise<string> {
  const root = ampleFileAgentRoot();
  const chat = await createConversation(root, title);
  for (const [role, content] of lines) {
    await appendMessage(root, chat.id, { id: randomUUID(), role, content, createdAt: new Date().toISOString() });
  }
  return chat.id;
}

async function until(condition: () => boolean, what: string): Promise<void> {
  for (let attempt = 0; attempt < 200; attempt++) {
    if (condition()) return;
    await new Promise((done) => setTimeout(done, 25));
  }
  assert.fail(`Timed out waiting for ${what}.`);
}

test("the AmpleFile Agent's recall tool searches every Connected Folder grouped by Role, narrows to one, and finds its own Chats", async (t) => {
  const base = await mkdtemp(join(tmpdir(), "amplefile-agent-recall-"));
  const api = await startLocalApi({
    port: 0, stateBase: join(base, "state"), connectedFolderBase: join(base, "content"), loadEnv: false,
    connectedFolderIndex: { embedder: conceptEmbedder(), extract: { pdf: null }, delays: { ...quiet, changedMs: 25 } },
  });
  t.after(async () => { await api.close(); await rm(base, { recursive: true, force: true }); });
  const clientsRoot = join(base, "Clients");
  const kitchenRoot = join(base, "Kitchen");
  const archiveRoot = join(base, "Archive");
  const copyRoot = join(managedWorkingCopiesRoot(), `worktree-${randomUUID()}`);
  assert.ok(isManagedWorkingCopyRoot(copyRoot));
  for (const root of [clientsRoot, kitchenRoot, archiveRoot, copyRoot]) await mkdir(root, { recursive: true });
  await writeFile(join(clientsRoot, "henderson.md"), "# Henderson\n\nThe renewal contract is still unsigned.\n");
  await writeFile(join(kitchenRoot, "recipes.md"), "Banana bread recipe: flour, then bake in the oven.\n");
  await writeFile(join(archiveRoot, "lease.md"), "An old lease agreement awaiting signature.\n");
  await writeFile(join(copyRoot, "henderson.md"), "# Henderson\n\nThe renewal contract is still unsigned.\n");
  const facade = api.actFacade;
  const clients = (await facade.registerConnectedFolder({ connectedFolderRoot: clientsRoot })).connectedFolder;
  const kitchen = (await facade.registerConnectedFolder({ connectedFolderRoot: kitchenRoot })).connectedFolder;
  const archive = (await facade.registerConnectedFolder({ connectedFolderRoot: archiveRoot })).connectedFolder;
  const copy = (await facade.registerConnectedFolder({ connectedFolderRoot: copyRoot })).connectedFolder;
  await writeRole(clientsRoot, "Client contracts and renewals");

  const agentScope = ampleFileAgentIndexScope();
  assert.equal(agentScope.chatsOnly, true);
  const byId = new Map<string, IndexedConnectedFolder>([clients, kitchen, archive, copy].map((folder) => [folder.id, { id: folder.id, connectedFolderRoot: folder.connectedFolderRoot }]));
  byId.set(agentScope.id, agentScope);
  const embedder = conceptEmbedder();
  const index = new ConnectedFolderIndexService({ preferences: optedInSearch(byId.keys()), embedder, extract: { pdf: null }, delays: quiet, resolve: async (id) => byId.get(id) ?? null });
  t.after(() => index.close());
  for (const folder of [clients, kitchen, copy]) await index.sync(byId.get(folder.id)!);
  const scheduled: string[] = [];
  const watched = {
    schedule: (folder: IndexedConnectedFolder, trigger: Parameters<ConnectedFolderIndexService["schedule"]>[1]) => { scheduled.push(`${folder.id}:${trigger}`); },
    status: (folder: IndexedConnectedFolder) => index.status(folder),
    recall: (folder: IndexedConnectedFolder, query: string, options: Parameters<ConnectedFolderIndexService["recall"]>[2]) => index.recall(folder, query, options),
  };
  const state = { connectedFolderIndex: watched } as unknown as LocalApiState;

  // The Agent's own Chats; a stray file in its working folder must never be read as a Connected Folder's.
  const planning = await agentChat("Henderson renewal planning", ["user", "Should we chase the Henderson renewal contract?"], ["assistant", "We decided to send the agreement for signature on Friday, then check again."]);
  const bread = await agentChat("Weekend baking", ["user", "Banana bread recipe with flour and the oven please."]);
  await writeFile(join(ampleFileAgentRoot(), "stray-notes.md"), "walnut walnut walnut stray note\n");

  // A real AmpleFile Agent session has the tool, built as the desktop builds it.
  const agentDir = join(base, "agent");
  await mkdir(join(agentDir, "extensions"), { recursive: true });
  const provider = { async resolveRuntime() { return { agentDir }; } };
  const client = new PiConversationClient("agent-recall", ampleFileAgentRoot(), provider, undefined, { role: "amplefile-agent", agentRecall: createAmpleFileAgentRecallToolHost(state, "agent-recall") });
  t.after(() => client.stop());
  const catalog = await client.getCatalog();
  assert.ok(catalog.tools.some((tool) => tool.name === "recall"), "the AmpleFile Agent session lists recall");
  const session = (client as unknown as { session: { agent: { state: { tools: Array<{ name: string; description: string; execute(id: string, args: unknown, signal?: AbortSignal): Promise<{ content: Array<{ text: string }> }> }> } } } }).session;
  const tool = session.agent.state.tools.find((candidate) => candidate.name === "recall")!;
  assert.match(tool.description, /which Worker knows about something, or what was said in your own earlier Chats/);
  assert.match(tool.description, /scope "my-chats"/);
  assert.match(tool.description, /Indexing runs on this computer.*calling model.*excerpts.*Role purposes/);
  assert.match(tool.description, /Read the original, or ask that Worker, before relying on or quoting anything/);
  assert.doesNotMatch(tool.description, /nested/, "the Agent has no tree");
  const call = async (args: unknown) => JSON.parse((await tool.execute(randomUUID(), args)).content[0]!.text) as Record<string, any>;

  // Default scope: every Connected Folder, grouped by folder with each Role; working copies out; never-indexed named and scheduled.
  const everywhere = await call({ query: "agreement awaiting signature" });
  assert.equal(everywhere.scope, "everywhere");
  assert.equal(everywhere.folders.length, 1);
  assert.equal(everywhere.folders[0].connectedFolder, clients.id);
  assert.equal(everywhere.folders[0].name, clients.name);
  assert.equal(everywhere.folders[0].role, "Client contracts and renewals");
  assert.equal(everywhere.folders[0].root, clientsRoot);
  assert.equal(everywhere.folders[0].hits[0].path, "henderson.md", "paths are relative to the folder's root");
  assert.match(everywhere.folders[0].hits[0].excerpt, /still unsigned/);
  assert.ok(!everywhere.folders.some((folder: { connectedFolder: string }) => folder.connectedFolder === copy.id), "a managed working copy is left out");
  assert.deepEqual(everywhere.notIndexed.map((folder: { connectedFolder: string }) => folder.connectedFolder), [archive.id]);
  assert.ok(scheduled.includes(`${archive.id}:query`), "a never-indexed folder is asked to index");
  assert.match(everywhere.coverage, /Asked the indexes of 3 Connected Folders for files and Worker Chats/);
  const filesOnly = await call({ query: "renewal", kinds: ["files"] });
  assert.match(filesOnly.coverage, /^Asked the indexes of 3 Connected Folders for files only\./);
  const chatsOnly = await call({ query: "renewal", connectedFolder: clients.name, kinds: ["chats"] });
  assert.match(chatsOnly.coverage, /^Asked the index of Clients for Worker Chats only\./);
  assert.match(everywhere.coverage, /1 folder not indexed yet \(Archive\): this is not the same as empty/);
  assert.match(everywhere.coverage, /1 managed working copy left out\./);
  assert.ok(!scheduled.some((entry) => entry.startsWith("amplefile-agent")), "searching Connected Folders never touches the Agent's own index");
  assert.equal(existsSync(connectedFolderIndexFile(agentScope.connectedFolderRoot)), false, "no search of Connected Folders ever creates or opens the Agent's own index");

  // Narrowing to one Connected Folder, by name or by id; a working copy stays out even when named.
  const narrowed = await call({ query: "banana bread", scope: "connected-folder", connectedFolder: kitchen.name });
  assert.deepEqual(narrowed.folders.map((folder: { connectedFolder: string }) => folder.connectedFolder), [kitchen.id]);
  assert.equal(narrowed.folders[0].hits[0].path, "recipes.md");
  const implied = await call({ query: "banana bread", connectedFolder: kitchen.id });
  assert.equal(implied.scope, "connected-folder");
  const none = await call({ query: "renewal contract", scope: "connected-folder", connectedFolder: copy.id });
  assert.deepEqual(none.folders, []);
  assert.match(none.coverage, /is a managed working copy, which is never searched: search its source Connected Folder instead\./);
  assert.doesNotMatch(none.coverage, /grep/, "the Agent's wording is not the Worker's");
  const unindexed = await call({ query: "lease agreement", scope: "connected-folder", connectedFolder: archive.id });
  assert.match(unindexed.coverage, /Archive has not been indexed yet; nothing here means unknown, not absent\. Search again shortly, or ask its Worker\./);
  assert.doesNotMatch(unindexed.coverage, /This Connected Folder|grep/);
  assert.match(narrowed.coverage, /^Asked the index of Kitchen for files and Worker Chats\./);
  await assert.rejects(() => call({ query: "x", scope: "connected-folder", connectedFolder: "No Such Folder" }), /not found/i);
  await assert.rejects(() => call({ query: "x", scope: "connected-folder" }), /needs connectedFolder/);

  // The Agent's own Chats: indexed by themselves, found by words and meaning, hits name the Chat's title and date.
  const mine = await call({ query: "send the agreement for signature", scope: "my-chats" });
  assert.equal(mine.scope, "my-chats");
  assert.equal(mine.hits[0].chat, "Henderson renewal planning");
  assert.equal(mine.hits[0].conversationId, planning);
  assert.match(mine.hits[0].written, /^\d{4}-\d{2}-\d{2}, /);
  assert.match(mine.hits[0].matched, /words/);
  assert.equal(mine.hits[0].path, undefined, "an Agent Chat hit has no file path");
  assert.match(mine.coverage, /Searched your own earlier Chats on this computer: 3 messages indexed, up to date\. The Chat you are in is left out \(includeThisChat true searches it\)\. Smart Search matched words and meaning\. Deleted Chats are not searched\./);
  const meaning = await call({ query: "unsigned lease", scope: "my-chats" });
  assert.equal(meaning.hits[0].chat, "Henderson renewal planning");
  assert.match(meaning.hits[0].matched, /meaning/);
  await assert.rejects(() => call({ query: "x", scope: "my-chats", kinds: ["chats"] }), /kinds does not apply/);
  // Nothing walked the Agent's working folder as a Connected Folder.
  const coverage = readConnectedFolderIndexCoverage(agentScope.connectedFolderRoot, embedder, false);
  assert.equal(coverage.state, "complete");
  assert.deepEqual(coverage.files, { indexed: 0, pending: 0, "not-downloaded": 0, binary: 0, "too-large": 0, unsupported: 0, unreadable: 0 });
  const stray = await index.recall(agentScope, "walnut", { kinds: ["files", "chats"], refresh: "background" });
  assert.deepEqual(stray.hits, [], "the working folder's files are never indexed");
  // Its index sits in machine-local state beside the transcript cache, in no folder.
  assert.ok(existsSync(connectedFolderIndexFile(agentScope.connectedFolderRoot)));
  assert.ok(connectedFolderIndexFile(agentScope.connectedFolderRoot).startsWith(join(base, "state", "state", "amplefile-agent")), "a fixed folder under the state root");
  assert.equal(existsSync(join(ampleFileAgentRoot(), "index")), false);
  for (const root of [clientsRoot, kitchenRoot, archiveRoot]) assert.equal(existsSync(join(root, ".amplefile", "index")), false);

  // Deleting an Agent Chat removes it from the index; in Recently Deleted it is not searched; restoring brings it back.
  const countMessages = () => readConnectedFolderIndexCoverage(agentScope.connectedFolderRoot, embedder, false).chatMessages;
  const countContents = () => { const db = new DatabaseSync(connectedFolderIndexFile(agentScope.connectedFolderRoot), { readOnly: true }); try { return Number((db.prepare("SELECT count(*) AS n FROM contents").get() as { n: number }).n); } finally { db.close(); } };
  const contentsBefore = countContents();
  assert.equal(countMessages(), 3);
  const removed = await fetch(`${api.origin}/api/amplefile-agent/conversations/${planning}`, { method: "DELETE" });
  assert.equal(removed.status, 200);
  // The delete itself removed the Chat's rows and the text only it held, before any sync.
  assert.equal(countMessages(), 1);
  assert.equal(countContents(), contentsBefore - 2, "the deleted Chat's passages left the disk with it");
  const gone = await call({ query: "send the agreement for signature", scope: "my-chats" });
  assert.ok(!gone.hits.some((hit: { conversationId: string }) => hit.conversationId === planning), "a Chat in Recently Deleted is not searched");
  const entry = (await facade.recentlyDeletedList()).entries.find((item) => item.displayName === "Henderson renewal planning" || item.name === "Henderson renewal planning");
  assert.ok(entry, "the deleted Chat is in Recently Deleted");
  await facade.recentlyDeletedRestore({ entry: entry.id });
  await until(() => countMessages() === 3, "the restored Chat to be indexed again");
  const back = await call({ query: "send the agreement for signature", scope: "my-chats" });
  assert.equal(back.hits[0].conversationId, planning);

  // An index at another schema version is deleted and rebuilt, never mixed (the same rule as every index).
  const file = connectedFolderIndexFile(agentScope.connectedFolderRoot);
  await rm(dirname(file), { recursive: true, force: true });
  await mkdir(dirname(file), { recursive: true });
  const old = new DatabaseSync(file);
  old.exec("CREATE TABLE chunks (id INTEGER); PRAGMA user_version = 99");
  old.close();
  await index.sync(agentScope);
  assert.equal(countMessages(), 3, "the Chats are indexed again in a fresh database");
});

test("the Agent's recall input is bounded, and the Worker's tool is unchanged", async () => {
  assert.throws(() => parseAgentRecallToolInput({}), /needs a query/);
  assert.throws(() => parseAgentRecallToolInput({ query: "x", scope: "tree" }), /scope must be everywhere, connected-folder or my-chats/);
  assert.throws(() => parseAgentRecallToolInput({ query: "x", scope: "everywhere", connectedFolder: "Kitchen" }), /goes with scope connected-folder/);
  assert.throws(() => parseAgentRecallToolInput({ query: "x", limit: 0 }), /limit must be/);
  assert.deepEqual(parseAgentRecallToolInput({ query: "  x ", limit: 500 }), { query: "x", limit: 20, scope: "everywhere" });
  assert.deepEqual(parseAgentRecallToolInput({ query: "x", connectedFolder: " Kitchen " }), { query: "x", limit: 8, scope: "connected-folder", connectedFolder: "Kitchen" });
  assert.deepEqual((agentRecallToolParameters.properties.scope as { enum: string[] }).enum, ["everywhere", "connected-folder", "my-chats"]);
  // The Worker's own tool keeps its scopes and its folder-or-tree meaning.
  assert.deepEqual((recallToolParameters.properties.scope as { enum: string[] }).enum, ["folder", "tree"]);
  assert.equal("connectedFolder" in recallToolParameters.properties, false);
});

test("the AmpleFile Agent is taught to use recall first, for Workers and for its own Chats", async (t) => {
  const base = await mkdtemp(join(tmpdir(), "amplefile-agent-recall-teaching-"));
  t.after(() => rm(base, { recursive: true, force: true }));
  configureAmpleFileStateRoot(join(base, "state"));
  await ensureAmpleFileAgentInstructions();
  const text = await readFile(join(ampleFileAgentRoot(), "AGENTS.md"), "utf8");
  assert.match(text, /- Recall: your own `recall` tool is your way to that same search and to your own memory\. Use it first to find which Worker knows about something/);
  assert.match(text, /scope `my-chats` to find what was said or decided in your own earlier Chats/);
  assert.match(text, /A hit is a pointer: read the original, or ask that Worker, before relying on or quoting it/);
  assert.match(text, /not yet indexed, which is not the same as empty or never said/);
  assert.match(text, /`amplefile search --everywhere --ranked` command above is the same search for shell agents outside AmpleFile; prefer the tool yourself/);
  // The command stays documented for outside agents.
  assert.match(text, /amplefile search --everywhere --ranked --query "<text>"[^\n]*find which Worker knows about something/);
  const skill = await readFile(join(ampleFileAgentRoot(), ".pi", "skills", "manage-connected-folders", "SKILL.md"), "utf8");
  assert.match(skill, /use your `recall` tool first \(scope everywhere; scope my-chats for what was said in your own earlier Chats\)\. For shell agents the same search is `amplefile search --everywhere --ranked/);
});
