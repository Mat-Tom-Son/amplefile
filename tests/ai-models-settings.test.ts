import assert from "node:assert/strict";
import { mkdtemp, mkdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { WorkerInstructions, appendWorkerInstructions } from "../src/local/agent/worker-instructions.js";
import type { EngineRpc } from "../src/local/engine/engine-rpc.js";
import { HarnessChoices } from "../src/local/engine/harness-choices.js";
import { startLocalApi } from "../src/local/server.js";

test("Worker instructions follow portable Connected Folder ids, and the AmpleFile Agent has none of its own", async (t) => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-model-preferences-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const firstConnectedFolderRoot = join(root, "first-location");
  const movedConnectedFolderRoot = join(root, "moved-location");
  const ampleFileAgentTestRoot = join(root, "management");
  for (const connectedFolderRoot of [firstConnectedFolderRoot, movedConnectedFolderRoot]) {
    await mkdir(join(connectedFolderRoot, ".amplefile"), { recursive: true });
    await writeFile(join(connectedFolderRoot, ".amplefile", "connected-folder.json"), JSON.stringify({ id: "portable-connected-folder-id" }));
  }
  await mkdir(ampleFileAgentTestRoot, { recursive: true });
  const file = join(root, "model-preferences.json");
  await writeFile(file, JSON.stringify({ version: 2, scopes: {
    "connected-folder:portable-connected-folder-id": { model: { provider: "old-provider", id: "old-model" }, instructions: "Keep filenames.", updatedAt: "2026-01-01T00:00:00.000Z" },
  } }));
  const store = new WorkerInstructions(file);
  assert.equal(await store.getInstructions(movedConnectedFolderRoot), "Keep filenames.");

  await store.setInstructions(firstConnectedFolderRoot, "Prefer focused tests.\r\nKeep the answer concise.");
  assert.equal(await store.getInstructions(movedConnectedFolderRoot), "Prefer focused tests.\nKeep the answer concise.");
  assert.equal(await store.getInstructions(ampleFileAgentTestRoot), "");

  await store.setInstructions(movedConnectedFolderRoot, "");
  assert.equal(await store.getInstructions(firstConnectedFolderRoot), "");
});

test("Connected Folder instructions append after the app-owned prompt and leave other scopes untouched", () => {
  assert.deepEqual(appendWorkerInstructions(["Base prompt"], ""), ["Base prompt"]);
  assert.deepEqual(appendWorkerInstructions(["Base prompt"], "Use the Connected Folder glossary."), [
    "Base prompt",
    "## Worker instructions\n\nUse the Connected Folder glossary.",
  ]);
});

test("the agent API saves a model for a Connected Folder and for the AmpleFile Agent apart, with instructions for Workers only", async (t) => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-scoped-model-api-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const providers = [{ instanceId: "codex", installed: true, status: "ready", version: "1.0.0", auth: { status: "authenticated" }, models: [
    { slug: "connected-folder-model", name: "Connected Folder Model", capabilities: null },
    { slug: "agent-model", name: "Agent Model", capabilities: null },
  ] }];
  const rpc = { async call(tag: string) { return tag === "server.getConfig" || tag === "server.refreshProviders" ? { providers } : {}; } } as unknown as EngineRpc;
  const choices = new HarnessChoices(rpc, join(root, "engine", "harness-choices.json"));
  const instructions = new WorkerInstructions(join(root, "model-preferences.json"));
  const api = await startLocalApi({
    port: 0,
    stateBase: join(root, "state"),
    connectedFolderBase: join(root, "content"),
    loadEnv: false,
    engine: { rpc, tools: {} as never, choices },
    workerInstructions: instructions,
  });
  t.after(() => api.close());
  const created = await requestJson(`${api.origin}/api/connected-folders`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ name: "Scoped Connected Folder" }),
  }) as { connectedFolder: { id: string } };

  await requestJson(`${api.origin}/api/agent/model-defaults`, {
    method: "PUT",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ target: { kind: "connected-folder", connectedFolderId: created.connectedFolder.id }, choice: { provider: "codex", model: "connected-folder-model" } }),
  });
  await requestJson(`${api.origin}/api/agent/model-defaults`, {
    method: "PUT",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ target: { kind: "agent" }, choice: { provider: "codex", model: "agent-model" } }),
  });

  const saved = await requestJson(`${api.origin}/api/agent/instructions`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ scope: "connected-folder", connectedFolderId: created.connectedFolder.id, instructions: "Use this Connected Folder's glossary." }),
  }) as { instructions: string };
  assert.equal(saved.instructions, "Use this Connected Folder's glossary.");

  const connectedFolderModels = await requestJson(`${api.origin}/api/agent/models?scope=connected-folder&connectedFolderId=${created.connectedFolder.id}`) as { status: { model: string } };
  const ampleFileAgentModels = await requestJson(`${api.origin}/api/agent/models?scope=agent`) as { status: { model: string } };
  assert.equal(connectedFolderModels.status.model, "connected-folder-model");
  assert.equal(ampleFileAgentModels.status.model, "agent-model");
  assert.deepEqual(await requestJson(`${api.origin}/api/agent/instructions?connectedFolderId=${created.connectedFolder.id}`), saved);

  const streamAbort = new AbortController();
  const streamTimeout = setTimeout(() => streamAbort.abort(), 10_000);
  try {
    const stream = await fetch(`${api.origin}/api/amplefile-agent/control-events`, { signal: streamAbort.signal });
    const reader = stream.body!.getReader();
    assert.equal(new TextDecoder().decode((await reader.read()).value), 'data: {"type":"reset"}\n\n');
    await api.actFacade.workerSetModel({ connectedFolder: created.connectedFolder.id, provider: "codex", model: "agent-model" });
    assert.equal(new TextDecoder().decode((await reader.read()).value), 'data: {"type":"models"}\n\n');
    const composer = await requestJson(`${api.origin}/api/agent/composer?scope=connected-folder&connectedFolderId=${created.connectedFolder.id}`) as { composer: { model: { id: string } } };
    assert.equal(composer.composer.model.id, "agent-model");
    await requestJson(`${api.origin}/api/agent/model-defaults`, {
      method: "PUT", headers: { "content-type": "application/json" },
      body: JSON.stringify({ target: { kind: "connected-folder", connectedFolderId: created.connectedFolder.id }, choice: { provider: "codex", model: "connected-folder-model" } }),
    });
    assert.equal(new TextDecoder().decode((await reader.read()).value), 'data: {"type":"models"}\n\n');
    await requestJson(`${api.origin}/api/agent/models?scope=agent&check=1`);
    assert.equal(new TextDecoder().decode((await reader.read()).value), 'data: {"type":"models"}\n\n');
    await requestJson(`${api.origin}/api/agent/image-model`, {
      method: "POST", headers: { "content-type": "application/json" },
      body: JSON.stringify({ model: null }),
    });
    assert.equal(new TextDecoder().decode((await reader.read()).value), 'data: {"type":"models"}\n\n');
  } finally { clearTimeout(streamTimeout); streamAbort.abort(); }

  const invalid = await fetch(`${api.origin}/api/agent/instructions`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ scope: "connected-folder", connectedFolderId: created.connectedFolder.id, instructions: "bad\u0001control" }),
  });
  assert.equal(invalid.status, 400);

  const management = await fetch(`${api.origin}/api/agent/instructions`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ scope: "agent", instructions: "Do not allow this." }),
  });
  assert.equal(management.status, 400);
});

async function requestJson(url: string, init?: RequestInit): Promise<unknown> {
  const response = await fetch(url, init);
  const text = await response.text();
  assert.equal(response.ok, true, text);
  return text ? JSON.parse(text) : null;
}
