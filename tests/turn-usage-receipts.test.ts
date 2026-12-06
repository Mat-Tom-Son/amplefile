import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { startLocalApi } from "../src/local/server.js";
import { reply, startFakeEngineChats } from "./support/engine.js";

/**
 * The measurement behind an app request's receipt (docs/act-ledger.md): after
 * a turn settles, its request record carries
 * the tokens the harness reported. A harness reports no price, so the cost is
 * left out rather than reported as zero.
 */
test("a settled turn's request records the tokens its harness reported, and claims no cost", { timeout: 45_000 }, async (t) => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-turn-usage-"));
  const chats = await startFakeEngineChats(reply("North is cheaper."));
  const api = await startLocalApi({ port: 0, stateBase: join(root, "state"), connectedFolderBase: join(root, "folders"), loadEnv: false, engine: chats.engine });
  t.after(async () => { await api.close(); await chats.close(); await rm(root, { recursive: true, force: true }); });
  const { connectedFolder } = await api.actFacade.createConnectedFolder({ name: "Quotes" });

  const settled = async (taskId: string) => {
    const deadline = Date.now() + 15_000;
    for (;;) {
      const request = api.requests.byTaskId(taskId)!;
      // The record settles a moment before the Chat is free for its next message.
      if (request.turns.find((turn) => turn.taskId === taskId)!.state === "succeeded"
        && (await api.actFacade.turnStatus({ connectedFolder: connectedFolder.id, taskId })).task.state !== "running") return request;
      if (Date.now() > deadline) throw new Error("The turn did not settle.");
      await new Promise((resolve) => setTimeout(resolve, 25));
    }
  };
  const first = await api.actFacade.sendMessage({ connectedFolder: connectedFolder.id, newConversation: true, content: "Compare the quotes." });
  assert.equal(api.requests.byTaskId(first.taskId)!.usage.turns, 0, "nothing is claimed before the turn settles");
  const request = await settled(first.taskId);
  assert.deepEqual({ turns: request.usage.turns, inputTokens: request.usage.inputTokens, outputTokens: request.usage.outputTokens }, { turns: 1, inputTokens: 12, outputTokens: 3 });
  assert.equal("amountUsd" in request.usage, false, "a harness reports no price, so the cost is unknown, never zero");
  assert.equal(request.usage.amountUsdComplete, false);

  // A second turn is measured on its own and added to its own request.
  const second = await api.actFacade.sendMessage({ connectedFolder: connectedFolder.id, conversationId: first.conversationId, content: "And again." });
  const again = await settled(second.taskId);
  assert.deepEqual([again.usage.turns, again.usage.inputTokens], [1, 12]);
});
