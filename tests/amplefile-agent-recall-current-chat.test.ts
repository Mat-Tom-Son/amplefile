import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import { createAgentRecallTool } from "../src/local/agent/amplefile-agent-recall-tool.js";
import { appendMessage, createConversation } from "../src/local/agent/chat-store.js";
import { ampleFileAgentIndexScope, createAmpleFileAgentRecallToolHost, removeLegacyAmpleFileAgentIndex } from "../src/local/api/recall.js";
import { clientKey, type LocalApiState } from "../src/local/api/state.js";
import type { ConnectedFolderIndexEmbedder } from "../src/local/index/embedder.js";
import { ConnectedFolderIndexService } from "../src/local/index/indexer.js";
import { ampleFileAgentRoot, configureAmpleFileStateRoot, connectedFolderStateKey } from "../src/local/state-paths.js";

/** Words-only: no vectors, so ranking is by words and the test needs no embedder. */
const wordsOnly: ConnectedFolderIndexEmbedder = {
  id: "test-none", dimension: 4, available: () => true,
  async embed(inputs) { return inputs.map(() => null); },
  async close() {},
};

test("my-chats leaves the Chat in progress out before the limit, and includeThisChat searches it without the request in progress", async (t) => {
  const base = await mkdtemp(join(tmpdir(), "amplefile-agent-recall-current-"));
  t.after(() => rm(base, { recursive: true, force: true }));
  configureAmpleFileStateRoot(join(base, "state"));
  const root = ampleFileAgentRoot();
  const at = (minute: number) => new Date(Date.UTC(2026, 10, 20, 10, minute)).toISOString();
  const older = await createConversation(root, "Merger notes");
  await appendMessage(root, older.id, { id: randomUUID(), role: "user", content: "The zanzibar merger closes in March.", createdAt: at(0) });
  // A long current Chat where nearly every message matches the query.
  const current = await createConversation(root, "Long Chat");
  await appendMessage(root, current.id, { id: randomUUID(), role: "user", content: "We settled the orbital budget at nine units.", createdAt: at(1) });
  for (let n = 0; n < 205; n++) {
    await appendMessage(root, current.id, { id: randomUUID(), role: n % 2 ? "assistant" : "user", content: `Step ${n}: the zanzibar merger zanzibar merger zanzibar merger point ${n} orbital budget.`, createdAt: at(2 + (n % 50)) });
  }
  await appendMessage(root, current.id, { id: randomUUID(), role: "user", content: "What was the orbital budget we settled?", createdAt: at(59) });
  const scope = ampleFileAgentIndexScope();
  const index = new ConnectedFolderIndexService({ embedder: wordsOnly, resolve: async () => scope, delays: { changedMs: 60_000 } });
  t.after(() => index.close());
  await index.sync(scope);
  const activeTurnIdsByKey = new Map([[clientKey(scope.id, current.id), "turn"]]);
  const state = { connectedFolderIndex: index, activeTurnIdsByKey, turnStore: { get: () => ({ userMessagePersisted: true, userMessageCreatedAt: at(59) }) } } as unknown as LocalApiState;
  const host = createAmpleFileAgentRecallToolHost(state, current.id);
  /** What the model reads back from the tool. */
  const said = async (args: unknown) => JSON.parse((await createAgentRecallTool(host).execute(args as never, { signal: new AbortController().signal, cwd: "/" })).content[0]!.text as string) as { coverage: string };

  // Default: the whole current Chat is out, so the older Chat is found however many current messages match.
  const merger = await host.recall({ scope: "my-chats", query: "zanzibar merger", limit: 5 });
  assert.deepEqual(merger.chats!.hits.map((hit) => hit.source === "chat" && hit.title), ["Merger notes"]);
  assert.equal(merger.chats!.currentChatLeftOut, true);

  // includeThisChat: an earlier message of this Chat can be found, the request in progress cannot.
  const inside = await host.recall({ scope: "my-chats", query: "what was the orbital budget we settled", limit: 20, includeThisChat: true });
  const texts = inside.chats!.hits.map((hit) => hit.excerpt);
  assert.ok(texts.some((text) => /settled the orbital budget at nine units/.test(text)), "something from earlier in this Chat is found");
  assert.ok(!texts.some((text) => /What was the orbital budget we settled\?/.test(text)), "the request in progress is never found");
  assert.equal(inside.chats!.currentRequestLeftOut, true);
  assert.match((await said({ scope: "my-chats", query: "what was the orbital budget we settled", limit: 20, includeThisChat: true })).coverage, /This Chat is searched, except the request you are answering now\./);
  activeTurnIdsByKey.clear();
  const noBoundary = await host.recall({ scope: "my-chats", query: "orbital budget", limit: 20, includeThisChat: true });
  assert.equal(noBoundary.chats!.currentChatLeftOut, true);
  assert.match((await said({ scope: "my-chats", query: "orbital budget", includeThisChat: true })).coverage, /start of the current request is unknown/);
  assert.ok(noBoundary.chats!.hits.every(hit => hit.source === "chat" && hit.conversationId !== current.id));
  // Without the option, nothing of this Chat appears.
  const outside = await host.recall({ scope: "my-chats", query: "what was the orbital budget we settled", limit: 20 });
  assert.ok(outside.chats!.hits.every((hit) => hit.source === "chat" && hit.conversationId !== current.id));
});

test("the Agent's recall takes includeThisChat only for my-chats", async () => {
  const asked: unknown[] = [];
  const tool = createAgentRecallTool({ recall: async (input) => { asked.push(input); return { chats: { hits: [] } } as never; } });
  const call = (args: unknown) => tool.execute(args as never, { signal: new AbortController().signal, cwd: "/" });
  await call({ query: "x", scope: "my-chats", includeThisChat: true });
  await call({ query: "x", scope: "my-chats", includeThisChat: false });
  assert.deepEqual(asked, [{ query: "x", limit: 8, scope: "my-chats", includeThisChat: true }, { query: "x", limit: 8, scope: "my-chats" }]);
  await assert.rejects(call({ query: "x", includeThisChat: true }), /goes with scope my-chats/);
  await assert.rejects(call({ query: "x", scope: "my-chats", includeThisChat: "yes" }), /true or false/);
});

test("the startup clean-up removes the old hashed state folder only when it holds nothing but what this code made", async (t) => {
  const base = await mkdtemp(join(tmpdir(), "amplefile-agent-recall-legacy-"));
  t.after(() => rm(base, { recursive: true, force: true }));
  configureAmpleFileStateRoot(join(base, "state"));
  const legacy = join(base, "state", "state", "connected-folders", connectedFolderStateKey(ampleFileAgentRoot()));
  await mkdir(join(legacy, "index"), { recursive: true });
  await writeFile(join(legacy, "index", "index.sqlite"), "old");
  await writeFile(join(legacy, "conversation-index.json"), "{}");
  await removeLegacyAmpleFileAgentIndex();
  assert.equal(existsSync(legacy), false, "the old folder, its cache with Chat titles included, is gone");
  await mkdir(join(legacy, "index"), { recursive: true });
  await writeFile(join(legacy, "conversation-index.json"), "{}");
  await writeFile(join(legacy, "mine.txt"), "someone else's");
  await removeLegacyAmpleFileAgentIndex();
  assert.equal(existsSync(join(legacy, "mine.txt")), true, "a folder with anything else in it is left alone");
  assert.equal(existsSync(join(legacy, "conversation-index.json")), true);
});
