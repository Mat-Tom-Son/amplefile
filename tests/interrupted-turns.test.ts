import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { startLocalApi, type LocalApiHandle } from "../src/local/server.js";
import { reply as scriptedReply, startFakeEngineChats } from "./support/engine.js";

/**
 * A turn cut off by AmpleFile closing: it is recorded like a
 * crash, never as a Stop the person asked for; the person continues it with an
 * ordinary message, and that turn is told the last one was cut off.
 */

async function waitFor(predicate: () => boolean | Promise<boolean>, label: string, timeoutMs = 20_000): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (!(await predicate())) {
    if (Date.now() > deadline) throw new Error(`Timed out waiting for ${label}.`);
    await new Promise((resolve) => setTimeout(resolve, 25));
  }
}

test("quitting mid-turn records an app interruption, and Continue starts an ordinary new turn", { timeout: 60_000 }, async (t) => {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-interrupted-turn-"));
  // The first turn starts a long command and never ends.
  const chats = await startFakeEngineChats((_messageId, send) => {
    send("turn-item.updated", { id: "c1", type: "command_execution", status: "in_progress", input: "sleep 30" });
  });
  const open = () => startLocalApi({ port: 0, stateBase: join(sandbox, "state"), connectedFolderBase: join(sandbox, "content"), loadEnv: false, engine: chats.engine });
  let api: LocalApiHandle = await open();
  t.after(async () => {
    await api.close().catch(() => undefined);
    await chats.close();
    await rm(sandbox, { recursive: true, force: true });
  });

  const { connectedFolder } = await api.actFacade.createConnectedFolder({ name: "Interrupted" });
  const sent = await api.actFacade.sendMessage({ connectedFolder: connectedFolder.id, newConversation: true, content: "Run the long command." });
  await waitFor(() => chats.calls.some((call) => call.tag === "orchestration.launchThread"), "the turn reaching its harness");
  await new Promise((resolve) => setTimeout(resolve, 300));

  // Quit while the tool runs, then start again.
  await api.close();
  api = await open();

  const status = await api.actFacade.turnStatus({ connectedFolder: connectedFolder.id, taskId: sent.taskId });
  assert.equal(status.task.state, "failed", "a quit is reported like a crash, not as a person's Stop");
  const request = api.requests.byTaskId(sent.taskId)!;
  assert.equal(request.turns[0]!.state, "interrupted");
  assert.notEqual(request.state, "stopped");
  const transcriptPath = `/api/connected-folders/${connectedFolder.id}/conversations/${sent.conversationId}`;
  const transcript = await (await fetch(new URL(transcriptPath, api.origin))).json() as { messages: Array<{ role: string; turnId?: string; interruption?: { reason: string; message: string } }> };
  const reply = transcript.messages.find((message) => message.role === "assistant" && message.turnId === sent.taskId)!;
  assert.equal(reply.interruption?.reason, "app_interrupted");
  assert.match(reply.interruption!.message, /AmpleFile closed before this turn finished/);
  assert.equal((reply.interruption as { partialResponse?: true }).partialResponse, undefined, "a turn that only ran a tool saved no reply text, and says so");

  // Continue is the person's ordinary message; the harness is told the last turn was cut off.
  chats.play(scriptedReply("Picked up where I left off."));
  const continued = await api.actFacade.sendMessage({ connectedFolder: connectedFolder.id, conversationId: sent.conversationId, content: "Continue where you left off." });
  await waitFor(async () => (await api.actFacade.turnStatus({ connectedFolder: connectedFolder.id, taskId: continued.taskId })).task.state !== "running", "the continued turn");
  assert.equal((await api.actFacade.turnStatus({ connectedFolder: connectedFolder.id, taskId: continued.taskId })).task.state, "succeeded");
  const told = chats.sent().findLast((text) => text.includes("Continue where you left off."))!;
  assert.match(told, /previous turn was cut off because AmpleFile closed/);
});
