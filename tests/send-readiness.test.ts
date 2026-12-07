import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { Readable } from "node:stream";
import test from "node:test";
import { createAmpleFileActFacade } from "../src/local/api/act-lane.js";
import { handleAmpleFileAgentRoutes } from "../src/local/api/amplefile-agent-routes.js";
import { handleChatRoutes } from "../src/local/api/chat-routes.js";
import type { LocalApiRequest, LocalApiState } from "../src/local/api/state.js";
import { AmpleFileTurnStore } from "../src/local/agent/turn-store.js";
import { createConversation, readConversation } from "../src/local/agent/chat-store.js";
import { createManagedConnectedFolder } from "../src/local/connected-folder.js";
import { ampleFileAgentRoot, configureAmpleFileStateRoot } from "../src/local/state-paths.js";
import { settingsEngine } from "./support/engine.js";

test("Worker and Agent Send routes and both CLI verbs refuse before writing a turn when no app can run a model", async t => {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-send-readiness-"));
  configureAmpleFileStateRoot(sandbox);
  t.after(async () => { configureAmpleFileStateRoot(undefined); await rm(sandbox, { recursive: true, force: true }); });
  const folder = await createManagedConnectedFolder("Notes", join(sandbox, "folders"));
  const chat = await createConversation(folder.connectedFolderRoot);
  const agent = await createConversation(ampleFileAgentRoot());
  const turnStore = await AmpleFileTurnStore.create({ stateRoot: sandbox });
  const state = { engine: settingsEngine(sandbox, []), maxBodyBytes: 1048576, acceptingTurns: true, turnAcceptances: new Set(), turnStore } as LocalApiState;
  const facade = createAmpleFileActFacade(state);
  const content = "Keep this draft.";
  const refusal = "Connect Your AI. Install an AI agent app and sign in under Settings → AI Providers.";
  async function post(path: string, handler: typeof handleChatRoutes, body: object) {
    const req = Object.assign(Readable.from([JSON.stringify(body)]), { headers: {} });
    return handler({ state, url: new URL(path, "http://localhost"), method: "POST", req } as LocalApiRequest);
  }
  for (const operation of [
    () => post(`/api/connected-folders/${folder.id}/conversations/${chat.id}/messages`, handleChatRoutes, { content }),
    () => post("/api/amplefile-agent/messages", handleAmpleFileAgentRoutes, { content, conversationId: agent.id }),
    () => post("/api/amplefile-agent/messages", handleAmpleFileAgentRoutes, { content, newConversation: true }),
  ]) await assert.rejects(operation, { statusCode: 409, apiCode: "connect_ai_required", message: refusal });
  for (const operation of [
    () => facade.sendMessage({ connectedFolder: folder.id, conversationId: chat.id, content }),
    () => facade.sendMessage({ connectedFolder: folder.id, newConversation: true, content }),
    () => facade.agentSend({ conversationId: agent.id, content, cwd: sandbox }),
  ]) await assert.rejects(operation, { code: "conflict", message: refusal });
  assert.deepEqual(turnStore.list(), []);
  for (const [root, id] of [[folder.connectedFolderRoot, chat.id], [ampleFileAgentRoot(), agent.id]]) {
    assert.equal((await readConversation(root!, id!)).some(m => m.role === "user" || m.role === "assistant"), false);
  }
});
