import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { reply, startFakeEngineChats } from "./support/engine.js";
import { startLocalApi } from "../src/local/server.js";
import type { AmpleFileKernel } from "../src/local/amplefile-kernel.js";

test("steering requires a running turn and never appends a message it could not deliver", async () => {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-steer-test-"));
  const chats = await startFakeEngineChats(reply("Done."));
  const api = await startLocalApi({
    port: 0,
    stateBase: join(sandbox, "state"),
    connectedFolderBase: join(sandbox, "content"),
    loadEnv: false,
    engine: chats.engine,
  });
  try {
    const created = await json(`${api.origin}/api/connected-folders`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ name: "Steer Connected Folder" }),
    }) as { connectedFolder: { id: string } };
    const connectedFolderId = created.connectedFolder.id;
    const conversation = await json(`${api.origin}/api/connected-folders/${connectedFolderId}/conversations`, { method: "POST" }) as { conversation: { id: string } };
    const conversationId = conversation.conversation.id;
    const messages = `${api.origin}/api/connected-folders/${connectedFolderId}/conversations/${conversationId}/messages`;

    const invalid = await fetch(messages, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ content: "hello", delivery: "followUp" }),
    });
    assert.equal(invalid.status, 400);

    const idle = await fetch(messages, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ content: "redirect please", delivery: "steer", turnId: "ended-turn", requestId: "late" }),
    });
    assert.equal(idle.status, 409, "with no turn running the caller must send normally");

    const accepted = await fetch(messages, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ content: "Carry on." }),
    });
    assert.equal(accepted.status, 202, await accepted.text());

    await waitForTurnToSettle(api.kernel, conversationId);
    const transcript = await json(`${api.origin}/api/connected-folders/${connectedFolderId}/conversations/${conversationId}`) as { messages: Array<{ role: string; content: string; delivery?: string }> };
    assert.equal(transcript.messages.some((message) => message.content === "redirect please"), false, "a refused steer leaves no trace in the transcript");
    assert.equal(transcript.messages.some((message) => message.delivery === "steer"), false);

    const runtime = await json(`${api.origin}/api/connected-folders/${connectedFolderId}/conversations/${conversationId}/runtime`) as { runtime: { thinkingLevel: string; thinkingLevels: string[] } };
    assert.ok(Array.isArray(runtime.runtime.thinkingLevels), "runtime state lists the levels the current model supports");
    // A model with no reasoning levels lists none and runs with thinking off.
    assert.ok(runtime.runtime.thinkingLevels.length ? runtime.runtime.thinkingLevels.includes(runtime.runtime.thinkingLevel) : runtime.runtime.thinkingLevel === "off");

    const nextLevel = runtime.runtime.thinkingLevels.find((level) => level !== runtime.runtime.thinkingLevel);
    if (nextLevel) {
      const changed = await json(`${api.origin}/api/connected-folders/${connectedFolderId}/conversations/${conversationId}/thinking`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ level: nextLevel }),
      }) as { thinking: { level: string }; runtime: { thinkingLevel: string } };
      assert.equal(changed.thinking.level, nextLevel);
      assert.equal(changed.runtime.thinkingLevel, nextLevel, "the selected reasoning level updates the Chat");
    }

    const badLevel = await fetch(`${api.origin}/api/connected-folders/${connectedFolderId}/conversations/${conversationId}/thinking`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ level: "galaxy-brain" }),
    });
    // This Chat's model has no reasoning levels, so a level it does not have is refused.
    assert.equal(badLevel.status, 400);
  } finally {
    await api.close();
    await chats.close();
    await rm(sandbox, { recursive: true, force: true });
  }
});

// The kernel task finishes after the turn's running flag clears, so waiting on
// it (rather than on the transcript) observes a fully settled turn.
async function waitForTurnToSettle(kernel: AmpleFileKernel, conversationId: string): Promise<void> {
  for (let attempt = 0; attempt < 200; attempt += 1) {
    const tasks = await kernel.getTasks({ kind: "system" });
    if (!tasks.tasks.some((task) => task.kind === "assistant_turn" && task.conversationId === conversationId)) return;
    await new Promise((resolvePromise) => setTimeout(resolvePromise, 25));
  }
  throw new Error("The turn did not settle.");
}

async function json(url: string, init?: RequestInit): Promise<unknown> {
  const response = await fetch(url, init);
  const body = await response.json();
  if (!response.ok) throw new Error(`${response.status}: ${JSON.stringify(body)}`);
  return body;
}
