import assert from "node:assert/strict";
import { mkdir, mkdtemp, rename, rm, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { fileURLToPath } from "node:url";
import { AmpleFileTurnStore } from "../src/local/agent/turn-store.js";
import { startEngineChats } from "../src/local/engine/engine-chats.js";
import { startLocalApi } from "../src/local/server.js";
import { builtEngine } from "../src/local/engine/dev-engine.js";
import { closeApiAndEngine } from "../src/local/server-shutdown.js";
import { startDesktopEngine } from "../desktop/src/desktop-engine.js";

test("a packaged app runs the engine in its resources, and refuses to start when it ships without one", async () => {
  const resources = await mkdtemp(join(tmpdir(), "amplefile-desktop-engine-"));
  try {
    const options = { packaged: true, resourcesPath: resources, userData: join(resources, "state") };
    await assert.rejects(startDesktopEngine(options), /has no AmpleFile Engine in it\. Install AmpleFile again\./);
    await mkdir(join(resources, "engine"));
    await writeFile(join(resources, "engine", "bin.mjs"), "");
    await assert.rejects(startDesktopEngine(options), /has no AmpleFile Engine/);
  } finally {
    await rm(resources, { recursive: true, force: true });
  }
});

test("a moved checkout runs the Engine in its own completed package", async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-moved-engine-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const checkout = join(root, "original");
  const output = join(checkout, "out", "engine");
  const folder = join(output, "package");
  await mkdir(folder, { recursive: true });
  await writeFile(join(folder, "bin.mjs"), "");
  await writeFile(join(folder, "node"), "");
  await assert.rejects(builtEngine(checkout), /engine:build/);
  await writeFile(join(output, "build.json"), "{");
  await assert.rejects(builtEngine(checkout), /engine:build/);
  await writeFile(join(output, "build.json"), JSON.stringify({ packageDigest: "test" }));
  const moved = join(root, "moved");
  await rename(checkout, moved);
  const pkg = join(moved, "out", "engine", "package");
  assert.deepEqual(await builtEngine(moved), { entry: join(pkg, "bin.mjs"), nodePath: join(pkg, "node") });
});

test("a packaged Engine start failure refuses Send with recovery instructions before recording the turn", async () => {
  const resources = await mkdtemp(join(tmpdir(), "amplefile-desktop-engine-"));
  const warnings: string[] = [];
  try {
    await mkdir(join(resources, "engine"));
    await writeFile(join(resources, "engine", "bin.mjs"), `throw new Error("Cannot find module 'missing-engine-dependency'");\n`);
    await symlink(process.execPath, join(resources, "engine", "node"));
    const engine = await startDesktopEngine({ packaged: true, resourcesPath: resources, userData: join(resources, "state") }, message => warnings.push(message));
    const api = await startLocalApi({ port: 0, stateBase: join(resources, "state"), connectedFolderBase: join(resources, "folders"), engine: engine.chats, loadEnv: false });
    try {
      await assert.rejects(engine.chats.choices!.list(), /The AmpleFile Engine stopped before it was ready/);
      assert.match(warnings.join("\n"), /The AmpleFile Engine did not start; it is started again when it is next needed: The AmpleFile Engine stopped before it was ready/);
      assert.match(warnings.join("\n"), /missing-engine-dependency/);
      const { connectedFolder } = await api.actFacade.createConnectedFolder({ name: "Engine test" });
      const scope = { connectedFolder: connectedFolder.id };
      const { conversation } = await api.actFacade.createConversation(scope);
      const chat = { ...scope, conversationId: conversation.id };
      const response = await fetch(`${api.origin}/api/connected-folders/${connectedFolder.id}/conversations/${conversation.id}/messages`, {
        method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ content: "Hello" }),
      });
      assert.equal(response.status, 503);
      const { error } = await response.json();
      assert.match(error, /^The AmpleFile Engine could not start\..*reopen AmpleFile.*reinstall AmpleFile/);
      assert.doesNotMatch(error, /missing-engine-dependency/);
      await assert.rejects(api.actFacade.sendMessage({ ...chat, content: "Hello" }), { code: "unavailable", message: error });
      assert.equal((await api.actFacade.conversationResult(chat)).total, 0);
      assert.deepEqual(api.requests.list(), []);
      assert.deepEqual((await AmpleFileTurnStore.create({ stateRoot: join(resources, "state") })).list(), []);
    } finally {
      await closeApiAndEngine(api.close, engine.stop);
    }
  } finally {
    await rm(resources, { recursive: true, force: true });
  }
});

test("the file manager can bootstrap while Engine setup is unresponsive, and setup reports its timeout", async t => {
  const state = await mkdtemp(join(tmpdir(), "amplefile-stalled-engine-"));
  process.env.FAKE_ENGINE_RECORD = join(state, "engine.jsonl");
  process.env.FAKE_ENGINE_STALLED_RPC = "server.updateSettings";
  const warning = Promise.withResolvers<string>();
  await mkdir(join(state, "engine"));
  await writeFile(join(state, "engine", "harness-choices.json"), "{");
  const engine = await startEngineChats({
    entry: fileURLToPath(new URL("./fixtures/fake-engine.mjs", import.meta.url)),
    home: join(state, "engine"), readyTimeoutMs: 1500, warn: warning.resolve,
  });
  const api = await startLocalApi({ port: 0, stateBase: state, connectedFolderBase: join(state, "content"), engine: engine.chats, loadEnv: false });
  t.after(async () => {
    await closeApiAndEngine(api.close, engine.stop);
    delete process.env.FAKE_ENGINE_RECORD;
    delete process.env.FAKE_ENGINE_STALLED_RPC;
    await rm(state, { recursive: true, force: true });
  });
  const first = await Promise.race([warning.promise, fetch(`${api.origin}/api/bootstrap`).then(response => response.json())]);
  assert.ok(typeof first !== "string", "the file manager opened before the Engine setup deadline");
  assert.deepEqual(first.connectedFolders, []);
  await assert.rejects(engine.chats.choices!.saved(), /restore.*try again/i);
  assert.match(await warning.promise, /did not answer in time/);
});


test("a cold Chat can select its model while an all-provider refresh would stall", async t => {
  const state = await mkdtemp(join(tmpdir(), "amplefile-cold-engine-"));
  process.env.FAKE_ENGINE_RECORD = join(state, "engine.jsonl");
  process.env.FAKE_ENGINE_STALLED_RPC = "server.refreshProviders";
  const engine = await startEngineChats({
    entry: fileURLToPath(new URL("./fixtures/fake-engine.mjs", import.meta.url)),
    home: state, readyTimeoutMs: 1500,
  });
  t.after(async () => {
    await engine.stop();
    delete process.env.FAKE_ENGINE_RECORD;
    delete process.env.FAKE_ENGINE_STALLED_RPC;
    await rm(state, { recursive: true, force: true });
  });
  assert.deepEqual(await engine.chats.choices!.chosen(), { id: "codex", model: "cold-model" });
});
