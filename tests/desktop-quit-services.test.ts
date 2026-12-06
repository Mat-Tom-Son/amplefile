import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { closeDesktopServices } from "../desktop/src/quit-coordinator.js";
import { AmpleFileTurnStore } from "../src/local/agent/turn-store.js";
import { ComputerHelper } from "../src/local/computer-control/helper.js";
import { startLocalApi } from "../src/local/server.js";
import { startFakeEngineChats } from "./support/engine.js";

test("Quit closes a stalled Engine, shuts down the helper and persists the interrupted turn", { timeout: 12_000 }, async t => {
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
  t.mock.method(ComputerHelper.prototype, "shutdown", async () => { helperStopped = true; });
  const stateRoot = join(root, "state");
  const api = await startLocalApi({
    engine, stateBase: stateRoot, connectedFolderBase: join(root, "folders"), port: 0, loadEnv: false,
    computerControl: { stateRoot: join(stateRoot, "assistant-tools"), helperAppPath: join(root, "unused.app") },
  });
  const { connectedFolder } = await api.actFacade.createConnectedFolder({ name: "Work" });
  const { conversation } = await api.actFacade.createConversation({ connectedFolder: connectedFolder.id });
  const { taskId } = await api.actFacade.sendMessage({ connectedFolder: connectedFolder.id, conversationId: conversation.id, content: "Start working." });
  await started;
  await closeDesktopServices(api.close, async () => { ended(); await fake.close(); }, async () => {});
  assert.ok(interruptRequested);
  assert.ok(helperStopped);
  assert.equal((await AmpleFileTurnStore.create({ stateRoot })).get(taskId)?.status, "interrupted");
});
