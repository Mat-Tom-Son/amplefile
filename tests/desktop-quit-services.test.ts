import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { closeApiAndEngine } from "../src/local/server-shutdown.js";
import { AmpleFileTurnStore } from "../src/local/agent/turn-store.js";
import { LinuxHelperClient } from "../src/local/computer-control/linux-transport.js";
import { ComputerHelper } from "../src/local/computer-control/helper.js";
import { startLocalApi } from "../src/local/server.js";
import { startFakeEngineChats } from "./support/engine.js";

test("API shutdown closes a stalled Engine, shuts down the helper and persists the interrupted turn", { timeout: 12_000 }, async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-quit-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  let running!: () => void;
  const started = new Promise<void>(resolve => { running = resolve; });
  const fake = await startFakeEngineChats(() => running());
  let ended!: () => void;
  const disconnected = new Promise<void>(resolve => { ended = resolve; });
  const { rpc } = fake.engine;
  let interruptRequested = false;
  const engine = { ...fake.engine, rpc: {
    ...rpc,
    async call<T>(tag: string, payload?: unknown): Promise<T> {
      if ((payload as { type?: string })?.type === "run.interrupt") {
        interruptRequested = true;
        await disconnected;
        throw new Error("Engine disconnected");
      }
      return rpc.call<T>(tag, payload);
    },
    stream(...args: Parameters<typeof rpc.stream>) {
      const stream = rpc.stream(...args);
      return { ...stream, done: Promise.race([stream.done, disconnected]) };
    },
  } };
  let helperStopped = false;
  if (process.platform === "linux") t.mock.method(LinuxHelperClient.prototype, "dispose", async () => { helperStopped = true; });
  else t.mock.method(ComputerHelper.prototype, "shutdown", async () => { helperStopped = true; });
  const stateRoot = join(root, "state");
  const api = await startLocalApi({
    engine, stateBase: stateRoot, connectedFolderBase: join(root, "folders"), port: 0, loadEnv: false,
    computerControl: { stateRoot: join(stateRoot, "assistant-tools"), helperAppPath: join(root, "unused.app") },
  });
  const { connectedFolder } = await api.actFacade.createConnectedFolder({ name: "Work" });
  const { conversation } = await api.actFacade.createConversation({ connectedFolder: connectedFolder.id });
  const { taskId } = await api.actFacade.sendMessage({ connectedFolder: connectedFolder.id, conversationId: conversation.id, content: "Start working." });
  await started;
  await closeApiAndEngine(api.close, async () => { ended(); await fake.close(); });
  assert.ok(interruptRequested);
  assert.ok(helperStopped);
  assert.equal((await AmpleFileTurnStore.create({ stateRoot })).get(taskId)?.status, "interrupted");
});

test("a renderer cannot reconnect its event stream while a committed Quit is draining services", { timeout: 5000 }, async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-quit-stream-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const api = await startLocalApi({ stateBase: join(root, "state"), connectedFolderBase: join(root, "folders"), port: 0, loadEnv: false });
  const events = api.origin + "/api/amplefile-agent/control-events";
  const stream = await fetch(events);
  assert.equal(stream.status, 200);
  const drain = Promise.withResolvers<void>();
  const closeJobs = api.jobs.close.bind(api.jobs);
  t.mock.method(api.jobs, "close", async () => { await drain.promise; await closeJobs(); });
  const closing = api.close();
  const controller = new AbortController();
  try {
    await stream.text();
    await assert.rejects(fetch(events, { signal: controller.signal }), /fetch failed/);
  } finally {
    controller.abort();
    drain.resolve();
    await closing;
  }
});
